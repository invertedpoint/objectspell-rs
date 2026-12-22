//! The two rules of wiring: names are unique, and every receiver matches its channel.

use std::collections::{BTreeMap, BTreeSet};

use crate::any_state::Facts;
use crate::wiring::WiringError;

/// One mistake per name that an earlier component already took, in order.
pub(crate) fn names(facts: &[&Facts]) -> Vec<WiringError> {
    let mut seen = BTreeSet::new();
    let mut mistakes = Vec::new();

    for facts in facts {
        if !seen.insert(facts.name.as_str()) {
            mistakes.push(WiringError::DuplicateName {
                name: facts.name.clone(),
            });
        }
    }

    mistakes
}

/// Every mistake of every receiver, component by component in the order given.
///
/// A component's channels go in alphabetical order, and for each one an unknown channel is
/// reported before the routes it misses. Names must be unique first (see [`first_mistake`]): the
/// map of what each channel sends is keyed by name.
pub(crate) fn receivers(facts: &[&Facts]) -> Vec<WiringError> {
    let mut sent: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for facts in facts {
        sent.insert(&facts.name, facts.routes.iter().copied().collect());
    }
    let connected: Vec<String> = sent.keys().map(|name| name.to_string()).collect();

    let mut mistakes = Vec::new();
    for facts in facts {
        // `declared` is a `BTreeMap`, so its channels come sorted.
        for (channel, handled) in &facts.declared {
            let Some(routes) = sent.get(channel.as_str()) else {
                mistakes.push(WiringError::UnknownChannel {
                    component: facts.name.clone(),
                    channel: channel.clone(),
                    connected: connected.clone(),
                });
                continue;
            };

            let missing: Vec<String> = routes
                .iter()
                .filter(|route| !handled.contains(**route))
                .map(|route| route.to_string())
                .collect();
            if !missing.is_empty() {
                mistakes.push(WiringError::MissingRoutes {
                    component: facts.name.clone(),
                    channel: channel.clone(),
                    missing,
                });
            }
        }
    }

    mistakes
}

/// The first mistake of the topology, or `None` if there is none.
///
/// Names are checked first: the map of what each channel sends, which the receiver rule reads, is
/// keyed by name, so a duplicate would silently collapse the pair and hide both.
pub(crate) fn first_mistake(facts: &[&Facts]) -> Option<WiringError> {
    names(facts)
        .into_iter()
        .next()
        .or_else(|| receivers(facts).into_iter().next())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn component(name: &str, routes: &[&'static str], declared: &[(&str, &[&str])]) -> Facts {
        let mut facts = Facts::new(name);
        facts.routes = routes.to_vec();
        for (channel, handled) in declared {
            facts.declared.insert(
                channel.to_string(),
                handled.iter().map(|route| route.to_string()).collect(),
            );
        }
        facts
    }

    /// `WiringError` has no `PartialEq`, so each mistake becomes one short line.
    fn lines(mistakes: Vec<WiringError>) -> Vec<String> {
        mistakes
            .into_iter()
            .map(|mistake| match mistake {
                WiringError::DuplicateName { name } => format!("duplicate {name}"),
                WiringError::UnknownChannel {
                    component, channel, ..
                } => format!("{component} listens to unknown {channel}"),
                WiringError::MissingRoutes {
                    component,
                    channel,
                    missing,
                } => format!("{component}.{channel} misses {}", missing.join(", ")),
            })
            .collect()
    }

    #[test]
    fn the_name_rule_returns_every_mistake_in_order() {
        let all: Vec<Facts> = ["A", "B", "A", "B", "A"]
            .into_iter()
            .map(Facts::new)
            .collect();
        let refs: Vec<&Facts> = all.iter().collect();

        assert_eq!(
            lines(names(&refs)),
            ["duplicate A", "duplicate B", "duplicate A"]
        );
    }

    #[test]
    fn the_receiver_rule_returns_every_mistake_in_order() {
        let source = component("Source", &["second", "first"], &[]);
        let early = component("Early", &[], &[("Source", &["first"]), ("Absent", &["x"])]);
        let late = component("Late", &[], &[("Zeta", &["y"]), ("Source", &[])]);

        assert_eq!(
            lines(receivers(&[&source, &early, &late])),
            [
                "Early listens to unknown Absent",
                "Early.Source misses second",
                "Late.Source misses first, second",
                "Late listens to unknown Zeta",
            ]
        );
    }
}

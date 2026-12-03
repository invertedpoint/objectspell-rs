//! refiner

use std::time::Duration;

#[objectspell::emitter]
pub trait Refiner {
    async fn refined(text: String);
}

#[objectspell::state]
pub struct Refiner {}

impl Refiner {
    pub fn new() -> Self {
        Self {
            ..Default::default()
        }
    }
}

#[objectspell::receiver]
impl Producer for Refiner {
    async fn item(&self, text: String) {
        tokio::time::sleep(Duration::from_millis(100)).await;
        self.refined(format!("{text}, refined")).await;
    }

    async fn done(&self) {}
}

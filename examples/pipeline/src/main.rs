//! A pipeline that drains before it stops.
//!
//! - `Producer` emits five items, then `done`
//! - `Refiner` takes 100 ms per item and emits `refined`
//! - `Store` writes each `refined` to a file, and a footer once the topology is silent
//! - `Connector` calls `disconnect()` on `done`, long before most results exist, or when `Store`
//!   cannot create its file

pub mod connector;
pub mod producer;
pub mod refiner;
pub mod store;

use objectspell::Connector;

use producer::Producer;
use refiner::Refiner;
use store::Store;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join("objectspell-pipeline.txt");

    let connector = Connector::new();
    let producer = Producer::new();
    let refiner = Refiner::new();
    let store = Store::new(path.clone());

    connector.connect((producer, refiner, store)).await?;

    // `disconnect()` came before most of the results. `connect()` returned only once they were
    // all written, so the file is complete.
    print!("{}", tokio::fs::read_to_string(&path).await?);

    Ok(())
}

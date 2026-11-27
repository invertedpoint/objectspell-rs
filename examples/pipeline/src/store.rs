//! store

use std::path::PathBuf;

use tokio::fs::File;
use tokio::io::{AsyncWriteExt, BufWriter};

#[objectspell::emitter]
pub trait Store {
    async fn file_creation_failed();
}

#[objectspell::state]
pub struct Store {
    path: PathBuf,
    out: Option<BufWriter<File>>,
    stored: usize,
}

impl Store {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            ..Default::default()
        }
    }
}

#[objectspell::receiver]
impl Connector for Store {
    async fn connected(&mut self) {
        match File::create(&self.path).await {
            Ok(file) => self.out = Some(BufWriter::new(file)),
            Err(error) => {
                eprintln!("Store: cannot create {}: {error}", self.path.display());
                self.file_creation_failed().await;
            }
        }
    }

    // Store brings no work in, so there is nothing to stop. It reports what it holds: at this
    // point the items are still on their way.
    async fn disconnecting(&self) {
        println!("Store: {} stored so far", self.stored);
    }

    // This cannot be `Drop`: tokio's `BufWriter` discards its buffer when dropped, and flushing
    // needs `.await`.
    async fn disconnected(&mut self) {
        let Some(mut out) = self.out.take() else {
            return;
        };
        let footer = format!("{} results\n", self.stored);
        out.write_all(footer.as_bytes())
            .await
            .expect("the footer is written");
        out.flush().await.expect("the file is flushed");
    }
}

#[objectspell::receiver]
impl Refiner for Store {
    async fn refined(&mut self, text: String) {
        let Some(out) = self.out.as_mut() else { return };
        out.write_all(format!("{text}\n").as_bytes())
            .await
            .expect("the item is written");
        self.stored += 1;
    }
}

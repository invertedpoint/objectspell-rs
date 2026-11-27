//! connector

use objectspell::Connector;

#[objectspell::receiver]
impl Producer for Connector {
    async fn item(&self, _text: String) {}

    async fn done(&self) {
        self.disconnect().await;
    }
}

// `disconnect()` acts once, so this and `Producer.done` can come in either order.
#[objectspell::receiver]
impl Store for Connector {
    async fn file_creation_failed(&self) {
        self.disconnect().await;
    }
}

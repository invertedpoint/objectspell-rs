//! producer

#[objectspell::emitter]
pub trait Producer {
    async fn item(text: String);
    async fn done();
}

#[objectspell::state]
pub struct Producer {}

impl Producer {
    pub fn new() -> Self {
        Self {
            ..Default::default()
        }
    }
}

#[objectspell::receiver]
impl Connector for Producer {
    async fn connected(&self) {
        for number in 1..=5 {
            self.item(format!("item {number}")).await;
        }
        self.done().await;
    }

    async fn disconnecting(&self) {}

    async fn disconnected(&self) {}
}

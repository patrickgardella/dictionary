use anyhow::{Context, Result};

/// Open on first copy so a missing desktop clipboard never blocks lookup.
/// Keep the handle alive to serve paste requests on Linux.
#[derive(Default)]
pub struct Clipboard {
    handle: Option<arboard::Clipboard>,
}

impl Clipboard {
    pub fn copy(&mut self, text: &str) -> Result<()> {
        let handle = match &mut self.handle {
            Some(handle) => handle,
            None => self
                .handle
                .insert(arboard::Clipboard::new().context("Cannot open the system clipboard")?),
        };
        handle
            .set_text(text)
            .context("Cannot copy text to the system clipboard")
    }
}

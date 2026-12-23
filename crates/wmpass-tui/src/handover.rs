//! The screen for handing one item to another device: through two codes that people scan or carry
//! as text, with nothing sent over a network. The receiving side shows a code holding a one-use
//! key, the sending side seals the item to that key, and the answer opens only there, once.

use std::time::Instant;

use wmpass_lan::share::{SHARE_TTL_MS, ShareReceiver};

use crate::engine::{Engine, now_ms};
use crate::input::Input;

/// Where a handover stands.
#[derive(Debug)]
pub enum Step {
    /// Receiving: the code the other device reads, and the only key that opens its answer.
    Offer { text: String, receiver: Option<ShareReceiver> },
    /// Sending: the item, waiting for the other device's code.
    Ask { id: String, title: String },
    /// Sending: the sealed item, for the other device to read.
    Sealed { text: String, title: String },
}

/// The screen's state.
#[derive(Debug)]
pub struct HandoverUi {
    pub step: Step,
    /// The answer or the other device's code, as pasted.
    pub input: Input,
    pub error: Option<String>,
    /// When the code shown was made, for the countdown.
    started: Instant,
    /// The person's choice of QR size: `Some(true)` for big cells, `None` for what fits.
    pub big: Option<bool>,
}

impl HandoverUi {
    fn at(step: Step) -> Self {
        Self { step, input: Input::new(), error: None, started: Instant::now(), big: None }
    }

    /// Gets an item from another device.
    pub fn receive() -> Self {
        let mut ui = Self::at(Step::Offer { text: String::new(), receiver: None });
        ui.offer();
        ui
    }

    /// Sends the item `id`.
    pub fn send(id: String, title: String) -> Self {
        Self::at(Step::Ask { id, title })
    }

    /// Shows a new code. The one before it stops working.
    fn offer(&mut self) {
        self.started = Instant::now();
        self.step = match ShareReceiver::new(now_ms()) {
            Ok(receiver) => Step::Offer { text: receiver.offer_text(), receiver: Some(receiver) },
            Err(e) => {
                self.error = Some(e.to_string());
                Step::Offer { text: String::new(), receiver: None }
            }
        };
    }

    /// Seconds left on the code shown.
    pub fn seconds_left(&self) -> u64 {
        (SHARE_TTL_MS / 1000).saturating_sub(self.started.elapsed().as_secs())
    }

    /// Puts a new code in place of one that has run out. Returns whether it did.
    pub fn tick(&mut self) -> bool {
        if !matches!(self.step, Step::Offer { .. }) || self.seconds_left() > 0 {
            return false;
        }
        self.offer();
        self.input.clear();
        self.error = Some("That code ran out. The other device needs this new one".to_owned());
        true
    }

    /// For tests: makes the code on screen as old as one that has run out.
    #[cfg(test)]
    pub fn run_out(&mut self) {
        self.started = self.started.checked_sub(std::time::Duration::from_millis(SHARE_TTL_MS)).expect("a clock that has run for two minutes");
    }

    /// The code on screen for the other device to read, if there is one.
    pub fn code(&self) -> Option<&str> {
        match &self.step {
            Step::Offer { text, .. } | Step::Sealed { text, .. } => Some(text).filter(|t| !t.is_empty()).map(String::as_str),
            Step::Ask { .. } => None,
        }
    }

    /// What was pasted, without the breaks a terminal puts in a long line.
    fn pasted(&self) -> String {
        self.input.text().split_whitespace().collect()
    }

    /// Opens the pasted answer into the vault, and answers the new item's id. An answer opens
    /// once, so one that fails brings a new code.
    pub fn open(&mut self, engine: &mut Engine) -> Option<String> {
        let answer = self.pasted();
        let Step::Offer { receiver, .. } = &mut self.step else { return None };
        if answer.is_empty() {
            return None;
        }
        // The two codes look much alike, and the wrong one is no reason to spend this one.
        if answer.starts_with("wmpass-offer:") {
            self.input.clear();
            self.error = Some("That is a code to send with. Paste the answer the other device gives".to_owned());
            return None;
        }
        match engine.receive_item(receiver.take()?, &answer) {
            Ok(id) => Some(id),
            Err(e) => {
                self.offer();
                self.input.clear();
                self.error = Some(format!("{e}. Here is a new code for the other device"));
                None
            }
        }
    }

    /// Seals the item to the pasted code.
    pub fn seal(&mut self, engine: &mut Engine) {
        let code = self.pasted();
        let Step::Ask { id, title } = &self.step else { return };
        if code.is_empty() {
            return;
        }
        match engine.seal_item(id, &code) {
            Ok(text) => {
                self.step = Step::Sealed { text, title: title.clone() };
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
        self.input.clear();
    }
}

//! Windows 以外には Store がない。

use super::Outcome;

#[derive(Clone)]
pub struct Update {
    pub version: String,
}

pub struct Asking;

pub fn is_available() -> bool {
    false
}

pub fn find() -> Result<Option<Update>, String> {
    Ok(None)
}

impl Update {
    pub fn can_be_silent(&self) -> bool {
        false
    }

    pub fn download(&self) -> Outcome {
        Outcome::Canceled
    }

    pub fn install(&self) -> Outcome {
        Outcome::Canceled
    }

    pub fn ask(&self, _owner: isize) -> Result<Asking, String> {
        Ok(Asking)
    }
}

impl Asking {
    pub fn wait(self) -> Outcome {
        Outcome::Canceled
    }
}

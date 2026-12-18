//! Whether an incoming call should still ring (`call-notification-state-api`): Talk's phone apps ask while they ring,
//! so a call answered or declined on another device, or ended, stops ringing here too.

use crate::conversations::BASE as V4;
use crate::ocs::OcsRequest;
use crate::{Client, Error, Result};

/// What the server says of a ringing call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ringing {
    /// Keep ringing.
    Ring,
    /// Stop, and say the call was missed: it ended (or none is on) before the account joined it.
    Missed,
    /// Stop: the account joined it, on this device or another, or the conversation is gone.
    Stop,
}

impl Client {
    /// Whether the call in a conversation should still ring for this account.
    pub async fn ringing(&self, token: &str) -> Result<Ringing> {
        const WHAT: &str = "whether the call still rings";
        self.require_credentials(WHAT)?;
        let response = self.request(reqwest::Method::GET, &format!("{V4}/call/{token}/notification-state"))?.ocs().send().await?;
        match response.status().as_u16() {
            200 => Ok(Ringing::Ring),
            201 => Ok(Ringing::Missed),
            404 => Ok(Ringing::Stop),
            401 => Err(Error::Unauthorized { what: WHAT }),
            status => Err(Error::Status { what: WHAT, status, message: None }),
        }
    }
}

//! When the apps play a sound (SPEC.md, "Sounds"): for new messages, and the ring of an incoming call, each always,
//! never, or unless the account's status is do not disturb, as Talk's desktop app offers.

use talk_api::user_status::StatusType;

/// When a sound plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SoundChoice {
    Always,
    /// Unless the account's status is do not disturb.
    #[default]
    UnlessDoNotDisturb,
    Never,
}

impl SoundChoice {
    /// Its name in the settings.
    pub fn key(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::UnlessDoNotDisturb => "unless-dnd",
            Self::Never => "never",
        }
    }

    /// From its name in the settings; the default for anything else.
    pub fn parse(key: &str) -> Self {
        match key {
            "always" => Self::Always,
            "never" => Self::Never,
            _ => Self::UnlessDoNotDisturb,
        }
    }

    /// Whether the sound plays, with the account's status as last known.
    pub fn plays(self, status: Option<StatusType>) -> bool {
        match self {
            Self::Always => true,
            Self::Never => false,
            Self::UnlessDoNotDisturb => status != Some(StatusType::Dnd),
        }
    }
}

/// The incoming call rings this long at most, unless answered, declined or ended sooner.
pub const RING_SECONDS: u64 = 45;
/// While it rings, the app asks this often whether it still should (`Client::ringing`), as Talk's own clients do; the
/// first time at once, before it rings (`ringing`, "The gate").
pub const RING_CHECK_SECONDS: u64 = 2;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn do_not_disturb_silences_only_the_middle_choice() {
        let dnd = Some(StatusType::Dnd);
        assert!(SoundChoice::Always.plays(dnd));
        assert!(!SoundChoice::UnlessDoNotDisturb.plays(dnd));
        assert!(!SoundChoice::Never.plays(Some(StatusType::Online)));
        assert!(SoundChoice::UnlessDoNotDisturb.plays(Some(StatusType::Busy)));
        assert!(SoundChoice::UnlessDoNotDisturb.plays(None));
    }

    #[test]
    fn choices_round_trip_and_unknown_is_the_default() {
        for choice in [SoundChoice::Always, SoundChoice::UnlessDoNotDisturb, SoundChoice::Never] {
            assert_eq!(SoundChoice::parse(choice.key()), choice);
        }
        assert_eq!(SoundChoice::parse("loud"), SoundChoice::UnlessDoNotDisturb);
    }
}

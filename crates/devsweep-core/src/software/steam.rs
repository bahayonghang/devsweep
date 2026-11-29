//! Steam is the only vendor handoff. A registry identity can select a numeric
//! game, but only the currently registered and verified client can receive it.
use super::{
    RegistryHive, SoftwareEligibility, SoftwareEligibilityReason as Reason,
    SoftwareEligibilityState, SoftwareEntryV1, SoftwareIdentity,
};
#[cfg(windows)]
pub(super) mod windows;

pub(super) fn app_id(identity: &SoftwareIdentity) -> Option<u32> {
    let SoftwareIdentity::Arp {
        hive: RegistryHive::CurrentUser,
        subkey,
        ..
    } = identity
    else {
        return None;
    };
    parse_app_id(subkey)
}

pub(super) fn parse_app_id(subkey: &str) -> Option<u32> {
    let digits = subkey.strip_prefix("Steam App ")?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u32>().ok().filter(|id| *id != 0)
}

pub(super) fn eligibility(
    base: SoftwareEligibility,
    identity: &SoftwareIdentity,
    client: impl FnOnce() -> Result<String, Reason>,
) -> (SoftwareEligibility, Option<String>) {
    if base.reason != Reason::RegistryOnlyManual
        || !matches!(identity, SoftwareIdentity::Arp { hive: RegistryHive::CurrentUser, subkey, .. } if subkey.starts_with("Steam App "))
    {
        return (base, None);
    }
    let evidence = app_id(identity)
        .ok_or(Reason::SteamInvalidAppId)
        .and_then(|_| client());
    match evidence {
        Ok(digest) => (
            SoftwareEligibility {
                state: SoftwareEligibilityState::Selectable,
                reason: Reason::EligibleSteamGame,
            },
            Some(digest),
        ),
        Err(reason) => (
            SoftwareEligibility {
                state: SoftwareEligibilityState::Manual,
                reason,
            },
            None,
        ),
    }
}

pub(super) fn registered_client_digest() -> Result<String, Reason> {
    #[cfg(windows)]
    {
        windows::bound_client().map(|file| file.digest)
    }
    #[cfg(not(windows))]
    {
        Err(Reason::SteamClientUnregistered)
    }
}

pub(super) fn game_digest(entry: &SoftwareEntryV1) -> Result<String, ()> {
    game_registration_digest(
        &entry.identity,
        entry.display_name.as_deref(),
        entry.publisher.as_deref(),
        entry.version.as_deref(),
    )
}

pub(super) fn game_registration_digest(
    identity: &SoftwareIdentity,
    name: Option<&str>,
    publisher: Option<&str>,
    version: Option<&str>,
) -> Result<String, ()> {
    super::file_authority::digest(&("devsweep.steam.game.v1", identity, name, publisher, version))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::software::RegistryView;
    #[test]
    fn steam_app_id_limits_registration_reasons_and_authority_precedence() {
        let manual = SoftwareEligibility {
            state: SoftwareEligibilityState::Manual,
            reason: Reason::RegistryOnlyManual,
        };
        let game = |digits: &str| SoftwareIdentity::Arp {
            hive: RegistryHive::CurrentUser,
            view: RegistryView::Registry64,
            subkey: format!("Steam App {digits}"),
        };
        for (digits, expected) in [
            ("1", Some(1)),
            ("4294967295", Some(u32::MAX)),
            ("0", None),
            ("4294967296", None),
            ("+1", None),
            ("-1", None),
            ("１", None),
            ("1/2", None),
            ("1 ", None),
            ("", None),
            ("1\0foo", None),
        ] {
            assert_eq!(app_id(&game(digits)), expected);
            let (result, proof) = eligibility(manual, &game(digits), || Ok("client".into()));
            assert_eq!(result.is_selectable(), expected.is_some());
            assert_eq!(proof.is_some(), expected.is_some());
            if expected.is_none() {
                assert_eq!(result.reason, Reason::SteamInvalidAppId);
            }
        }
        for reason in [
            Reason::SteamClientUnregistered,
            Reason::SteamClientUnverified,
        ] {
            assert_eq!(
                eligibility(manual, &game("42"), || Err(reason)).0,
                SoftwareEligibility { reason, ..manual }
            );
        }
        for reason in [
            Reason::ProtectedProduct,
            Reason::NoRemove,
            Reason::SourceIncomplete,
            Reason::ConflictingIdentity,
        ] {
            assert_eq!(
                eligibility(
                    SoftwareEligibility { reason, ..manual },
                    &game("42"),
                    || panic!("should not probe")
                )
                .0
                .reason,
                reason
            );
        }
        let machine = SoftwareIdentity::Arp {
            hive: RegistryHive::LocalMachine,
            view: RegistryView::Registry32,
            subkey: "Steam App 42".into(),
        };
        assert_eq!(
            eligibility(manual, &machine, || panic!("machine")).0,
            manual
        );
    }
}

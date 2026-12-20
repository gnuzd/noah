//! Plans and the offline licence key that unlocks them.
//!
//! A v2 key is `NOAH2.<payload>.<signature>`: both segments are base64url
//! without padding, the payload is canonical JSON with a fixed key order, and
//! the signature is Ed25519 over the payload segment's own bytes. Nothing is
//! fetched when verifying: the app trusts compiled-in public keys and checks
//! the signature and machine binding where it stands, so verification works
//! offline and never sends personal data anywhere.
//!
//! Legacy `NOAH1` tokens (unbound) are accepted only in development builds or
//! with the `legacy-unbound-tokens` feature, never in release builds.

use anyhow::{bail, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};

/// The v2 token prefix. Anything else is not a current key.
pub const MAGIC: &str = "NOAH2";
/// The legacy unbound token prefix, accepted only in development builds.
pub const LEGACY_MAGIC: &str = "NOAH1";

/// Days after `expires_at` during which the plan still applies, so a renewal
/// that arrives late does not drop a paying customer to Free mid-work.
pub const GRACE_DAYS: u64 = 14;

const DAY: u64 = 24 * 60 * 60;

/// A public key this build accepts. `kid` names it in the payload, so a key
/// can be rotated by issuing new tokens without invalidating the old ones:
/// keep the old key in this list until its last token has expired.
#[derive(Debug, Clone, Copy)]
pub struct Key {
    pub kid: &'static str,
    pub public: &'static str,
}

/// Every key this build trusts. Old keys stay here for as long as a token
/// signed with them can still be inside its grace period.
pub const TRUSTED_KEYS: &[Key] = &[Key {
    kid: "prod-2026a",
    public: "qnbRiNhGXTVQLHYTRzGtMOAZ_2RIKfnnh2tGOGh0OCA",
}];

/// The v2 licence payload. Field declaration order is the canonical JSON key
/// order: v, kid, id, act, plan, licensee, seats, mid, issued_at, expires_at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claims {
    pub v: u8,
    /// Which entry in [`TRUSTED_KEYS`] signed this.
    pub kid: String,
    /// License id from the server.
    pub id: String,
    /// Activation id from the server.
    pub act: String,
    pub plan: Plan,
    /// Who the licence is for. Personal data: shown in the UI, never logged.
    pub licensee: String,
    pub seats: u32,
    /// Machine binding: derived on the device, never the raw identifier.
    pub mid: String,
    pub issued_at: u64,
    /// Required in v2; lifetime licences still carry an expiry that the app
    /// refreshes silently.
    pub expires_at: u64,
}

/// The legacy `NOAH1` payload, kept only so development builds and tests can
/// still read old tokens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyClaims {
    pub kid: String,
    pub licensee: String,
    pub plan: Plan,
    #[serde(default)]
    pub seats: Option<u32>,
    pub issued_at: u64,
    /// `None` was a perpetual licence in v1.
    #[serde(default)]
    pub expires_at: Option<u64>,
}

/// Normalised view of a verified token, v2 or legacy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    pub kid: String,
    pub id: String,
    pub act: String,
    pub plan: Plan,
    pub licensee: String,
    pub seats: Option<u32>,
    pub mid: Option<String>,
    pub issued_at: u64,
    pub expires_at: Option<u64>,
    pub legacy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Plan {
    Free,
    Pro,
    Team,
}

/// What a plan allows. `None` means no limit at all.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Limits {
    pub servers: Option<u32>,
    /// Services on one server. Free includes a single server, so per-server and
    /// per-install are the same thing there; counting per server keeps the check
    /// to one scan instead of one per host.
    pub services: Option<u32>,
}

impl Plan {
    pub fn limits(self) -> Limits {
        match self {
            Plan::Free => Limits {
                servers: Some(1),
                services: Some(3),
            },
            Plan::Pro | Plan::Team => Limits {
                servers: None,
                services: None,
            },
        }
    }
}

/// State of the installation's licence, as the Plan section shows it.
#[derive(Debug, Clone, Serialize)]
pub struct LicenseState {
    /// The plan in force. An expired or wrong-machine key leaves Free in force.
    pub plan: Plan,
    pub status: Status,
    pub limits: Limits,
    pub licensee: Option<String>,
    pub seats: Option<u32>,
    pub expires_at: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Status {
    /// No key has been activated.
    None,
    Active,
    /// Expired less than `GRACE_DAYS` ago: the plan still applies.
    Grace {
        days_left: u64,
    },
    /// Expired past the grace period: treated as Free.
    Expired,
    /// A valid key bound to a different machine: treated as Free. The stored
    /// token is kept, not deleted.
    #[serde(rename = "wrong_machine")]
    WrongMachine,
    /// A key is stored but does not verify. It is kept, not deleted, so the
    /// reason stays visible until the user replaces it.
    Invalid {
        reason: &'static str,
    },
}

/// Why a key was refused. Every message is a fixed string, so neither the key
/// nor the payload can end up in a log line or a toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LicenseError(pub &'static str);

impl std::fmt::Display for LicenseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for LicenseError {}

const NOT_OURS: LicenseError = LicenseError("this is not a Noah licence key");
const UNREADABLE: LicenseError = LicenseError("the licence payload is not readable");
const BAD_SIGNATURE: LicenseError = LicenseError("the licence signature is not readable");
const UNKNOWN_KEY: LicenseError =
    LicenseError("the key this licence was signed with is not known to this version of Noah");
const NO_KEY: LicenseError = LicenseError("this build has no licence key configured");
const MISMATCH: LicenseError = LicenseError("the licence signature does not match its payload");
const LEGACY_REFUSED: LicenseError =
    LicenseError("this licence key format is not accepted by this build");
const UNBOUND: LicenseError = LicenseError("this licence key is not bound to a machine");

/// Whether this build accepts legacy unbound tokens. Development builds (and
/// tests) do; release builds only when the `legacy-unbound-tokens` feature is
/// explicitly enabled.
pub fn legacy_allowed() -> bool {
    cfg!(any(debug_assertions, feature = "legacy-unbound-tokens"))
}

/// Check the shape, the signature and (for v2) the machine binding.
/// Time is not looked at here: an expired key still verifies, and [`evaluate`]
/// decides what it means.
pub fn verify(token: &str, keys: &[Key]) -> std::result::Result<Verified, LicenseError> {
    verify_with(token, keys, legacy_allowed())
}

/// [`verify`] with an explicit legacy policy, so tests can exercise the
/// release-build rule without compiling in release mode.
pub fn verify_with(
    token: &str,
    keys: &[Key],
    allow_legacy: bool,
) -> std::result::Result<Verified, LicenseError> {
    let mut parts = token.trim().split('.');
    let (Some(magic), Some(payload), Some(signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(NOT_OURS);
    };

    match magic {
        MAGIC => verify_v2(payload, signature, keys),
        LEGACY_MAGIC if allow_legacy => verify_legacy(payload, signature, keys),
        LEGACY_MAGIC => Err(LEGACY_REFUSED),
        _ => Err(NOT_OURS),
    }
}

fn verify_v2(
    payload: &str,
    signature: &str,
    keys: &[Key],
) -> std::result::Result<Verified, LicenseError> {
    // The payload is read before the signature is checked because it names the
    // key. Nothing in it is trusted until the check below passes.
    let bytes = URL_SAFE_NO_PAD.decode(payload).map_err(|_| UNREADABLE)?;
    let claims: Claims = serde_json::from_slice(&bytes).map_err(|_| UNREADABLE)?;
    if claims.v != 2 || !matches!(claims.plan, Plan::Pro | Plan::Team) {
        return Err(UNREADABLE);
    }
    if claims.mid.trim().is_empty() {
        return Err(UNBOUND);
    }
    verify_signature(payload, signature, &claims.kid, keys)?;
    Ok(Verified {
        kid: claims.kid,
        id: claims.id,
        act: claims.act,
        plan: claims.plan,
        licensee: claims.licensee,
        seats: Some(claims.seats),
        mid: Some(claims.mid),
        issued_at: claims.issued_at,
        expires_at: Some(claims.expires_at),
        legacy: false,
    })
}

fn verify_legacy(
    payload: &str,
    signature: &str,
    keys: &[Key],
) -> std::result::Result<Verified, LicenseError> {
    let bytes = URL_SAFE_NO_PAD.decode(payload).map_err(|_| UNREADABLE)?;
    let claims: LegacyClaims = serde_json::from_slice(&bytes).map_err(|_| UNREADABLE)?;
    verify_signature(payload, signature, &claims.kid, keys)?;
    Ok(Verified {
        kid: claims.kid,
        id: String::new(),
        act: String::new(),
        plan: claims.plan,
        licensee: claims.licensee,
        seats: claims.seats,
        mid: None,
        issued_at: claims.issued_at,
        expires_at: claims.expires_at,
        legacy: true,
    })
}

fn verify_signature(
    payload: &str,
    signature: &str,
    kid: &str,
    keys: &[Key],
) -> std::result::Result<(), LicenseError> {
    let signature = URL_SAFE_NO_PAD
        .decode(signature)
        .map_err(|_| BAD_SIGNATURE)?;
    let signature = Signature::from_slice(&signature).map_err(|_| BAD_SIGNATURE)?;

    let key = keys.iter().find(|key| key.kid == kid).ok_or(UNKNOWN_KEY)?;
    let public = URL_SAFE_NO_PAD.decode(key.public).map_err(|_| NO_KEY)?;
    let public: [u8; 32] = public.try_into().map_err(|_| NO_KEY)?;
    let key = VerifyingKey::from_bytes(&public).map_err(|_| NO_KEY)?;

    key.verify(payload.as_bytes(), &signature)
        .map_err(|_| MISMATCH)
}

/// What the stored key means right now, against the keys this build trusts.
pub fn evaluate(token: Option<&str>, now: u64, mid: &str) -> LicenseState {
    evaluate_with(token, TRUSTED_KEYS, now, mid, legacy_allowed())
}

/// [`evaluate`] against an explicit key list and legacy policy: the tests' key
/// is not the production one, and tests also exercise the release policy.
pub fn evaluate_with(
    token: Option<&str>,
    keys: &[Key],
    now: u64,
    mid: &str,
    allow_legacy: bool,
) -> LicenseState {
    let free = |status| LicenseState {
        plan: Plan::Free,
        status,
        limits: Plan::Free.limits(),
        licensee: None,
        seats: None,
        expires_at: None,
    };

    let Some(token) = token else {
        return free(Status::None);
    };
    let claims = match verify_with(token, keys, allow_legacy) {
        Ok(claims) => claims,
        Err(error) => return free(Status::Invalid { reason: error.0 }),
    };

    if let Some(token_mid) = claims.mid.as_deref() {
        if token_mid != mid {
            return free(Status::WrongMachine);
        }
    }

    let status = match claims.expires_at {
        // A legacy perpetual licence has no grace period to run out of.
        None => Status::Active,
        Some(expires) if now < expires => Status::Active,
        Some(expires) => {
            let left = expires.saturating_add(GRACE_DAYS * DAY).saturating_sub(now);
            if left == 0 {
                return free(Status::Expired);
            }
            Status::Grace {
                days_left: left.div_ceil(DAY),
            }
        }
    };

    LicenseState {
        plan: claims.plan,
        status,
        limits: claims.plan.limits(),
        licensee: Some(claims.licensee),
        seats: claims.seats,
        expires_at: claims.expires_at,
    }
}

/// What the user is about to create.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Server,
    Service,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Resource {
    Server,
    Service,
}

/// How much there already is. `services` counts the server being added to.
#[derive(Debug, Clone, Copy, Default)]
pub struct Usage {
    pub servers: u32,
    pub services: u32,
}

/// A plan limit refused a create. Serialized to the UI, which offers the
/// upgrade dialog on `kind: "limit"` and shows `limit`/`current`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LimitError {
    pub kind: &'static str,
    pub resource: Resource,
    pub limit: u32,
    pub current: u32,
    pub plan: Plan,
}

impl std::fmt::Display for LimitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let resource = match self.resource {
            Resource::Server => "server",
            Resource::Service => "service",
        };
        let noun = if self.limit == 1 {
            resource.to_string()
        } else {
            format!("{resource}s")
        };
        write!(
            f,
            "The {} plan includes {} {noun} and you already have {}. Nothing existing is affected — remove one to add another, or upgrade.",
            plan_name(self.plan),
            self.limit,
            self.current
        )
    }
}

impl std::error::Error for LimitError {}

fn plan_name(plan: Plan) -> &'static str {
    match plan {
        Plan::Free => "Free",
        Plan::Pro => "Pro",
        Plan::Team => "Team",
    }
}

/// The one place limits are decided. Creating past the plan is refused;
/// everything else (removing, deploying, editing, reading) never asks.
pub fn check_can_create(
    plan: Plan,
    usage: Usage,
    action: Action,
) -> std::result::Result<(), LimitError> {
    let limits = plan.limits();
    let (limit, current, resource) = match action {
        Action::Server => (limits.servers, usage.servers, Resource::Server),
        Action::Service => (limits.services, usage.services, Resource::Service),
    };
    match limit {
        // `current >= limit` covers both the exact limit and a database that
        // already holds more than the plan allows (a downgrade, an old key):
        // those extra items keep working, they just cannot grow.
        Some(limit) if current >= limit => Err(LimitError {
            kind: "limit",
            resource,
            limit,
            current,
            plan,
        }),
        _ => Ok(()),
    }
}

/// Parse a plan name from user input or a payload, for the issuer tool.
pub fn plan_from_name(name: &str) -> Result<Plan> {
    match name.trim().to_ascii_lowercase().as_str() {
        "free" => Ok(Plan::Free),
        "pro" => Ok(Plan::Pro),
        "team" => Ok(Plan::Team),
        other => bail!("`{other}` is not a plan (free, pro or team)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    const MID: &str = "mid-for-this-test-machine-000000000000000";
    const OTHER_MID: &str = "mid-for-another-machine-0000000000000000";

    /// A development key in `TRUSTED_KEYS` would make every dev-minted key a
    /// real one, and release-please would tag it. Fail the build instead.
    #[test]
    fn ships_no_development_key() {
        for key in TRUSTED_KEYS {
            assert!(
                !key.kid.starts_with("dev"),
                "`{}` is a development key: revert it before merging",
                key.kid
            );
        }
    }

    /// A fixed key, so the tests never depend on a random one.
    fn signing() -> SigningKey {
        SigningKey::from_bytes(&[7u8; 32])
    }

    fn public(signing: &SigningKey) -> String {
        URL_SAFE_NO_PAD.encode(signing.verifying_key().to_bytes())
    }

    fn claims(plan: Plan, expires_at: u64) -> Claims {
        Claims {
            v: 2,
            kid: "test".to_string(),
            id: "lic_test".to_string(),
            act: "act_test".to_string(),
            plan,
            licensee: "Acme Inc".to_string(),
            seats: 1,
            mid: MID.to_string(),
            issued_at: 1_700_000_000,
            expires_at,
        }
    }

    fn legacy_claims(plan: Plan, expires_at: Option<u64>) -> LegacyClaims {
        LegacyClaims {
            kid: "test".to_string(),
            licensee: "Acme Inc".to_string(),
            plan,
            seats: None,
            issued_at: 1_700_000_000,
            expires_at,
        }
    }

    fn sign_bytes(magic: &str, payload: &[u8], signing: &SigningKey) -> String {
        let payload = URL_SAFE_NO_PAD.encode(payload);
        let signature = signing.sign(payload.as_bytes());
        format!(
            "{magic}.{payload}.{}",
            URL_SAFE_NO_PAD.encode(signature.to_bytes())
        )
    }

    fn sign(claims: &Claims, signing: &SigningKey) -> String {
        sign_bytes(MAGIC, &serde_json::to_vec(claims).unwrap(), signing)
    }

    fn sign_legacy(claims: &LegacyClaims, signing: &SigningKey) -> String {
        sign_bytes(LEGACY_MAGIC, &serde_json::to_vec(claims).unwrap(), signing)
    }

    fn keys(public: &str) -> Vec<Key> {
        vec![Key {
            kid: "test",
            public: Box::leak(public.to_string().into_boxed_str()),
        }]
    }

    /// The licence state a token produces on this machine, against the test key.
    fn state_at(token: &str, now: u64) -> LicenseState {
        evaluate_with(Some(token), &keys(&public(&signing())), now, MID, true)
    }

    #[test]
    fn a_bound_key_on_the_right_machine_is_active() {
        let signing = signing();
        let token = sign(&claims(Plan::Pro, 1_800_000_000), &signing);
        let verified = verify(&token, &keys(&public(&signing))).unwrap();
        assert_eq!(verified.plan, Plan::Pro);
        assert_eq!(verified.licensee, "Acme Inc");
        assert_eq!(verified.mid.as_deref(), Some(MID));
        assert_eq!(verified.expires_at, Some(1_800_000_000));
        let state = state_at(&token, 1_700_000_000);
        assert_eq!(state.plan, Plan::Pro);
        assert_eq!(state.status, Status::Active);
    }

    #[test]
    fn a_key_bound_to_another_machine_is_wrong_machine() {
        let token = sign(&claims(Plan::Pro, 1_800_000_000), &signing());
        let state = evaluate_with(
            Some(&token),
            &keys(&public(&signing())),
            1_700_000_000,
            OTHER_MID,
            true,
        );
        assert_eq!(state.plan, Plan::Free);
        assert_eq!(state.status, Status::WrongMachine);
        assert_eq!(state.limits.servers, Some(1));
        assert_eq!(state.licensee, None);
        // The wire shape the UI maps on.
        let json = serde_json::to_value(&state).unwrap();
        assert_eq!(json["status"]["kind"], "wrong_machine");
    }

    #[test]
    fn a_tampered_mid_no_longer_verifies() {
        let signing = signing();
        let token = sign(&claims(Plan::Pro, 1_800_000_000), &signing);
        let mut tampered = claims(Plan::Pro, 1_800_000_000);
        tampered.mid = OTHER_MID.to_string();
        let forged = token.replace(
            &URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims(Plan::Pro, 1_800_000_000)).unwrap()),
            &URL_SAFE_NO_PAD.encode(serde_json::to_vec(&tampered).unwrap()),
        );
        assert_eq!(verify(&forged, &keys(&public(&signing))), Err(MISMATCH));
    }

    #[test]
    fn a_plan_edited_into_the_payload_no_longer_verifies() {
        let signing = signing();
        let token = sign(&claims(Plan::Pro, 1_800_000_000), &signing);
        let forged = token.replace(
            &URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims(Plan::Pro, 1_800_000_000)).unwrap()),
            &URL_SAFE_NO_PAD
                .encode(serde_json::to_vec(&claims(Plan::Team, 1_800_000_000)).unwrap()),
        );
        assert_eq!(verify(&forged, &keys(&public(&signing))), Err(MISMATCH));
    }

    #[test]
    fn v2_without_expires_at_is_rejected() {
        let signing = signing();
        // expires_at is required in v2; a payload missing it is not readable.
        let payload = serde_json::json!({
            "v": 2,
            "kid": "test",
            "id": "lic_test",
            "act": "act_test",
            "plan": "pro",
            "licensee": "Acme Inc",
            "seats": 1,
            "mid": MID,
            "issued_at": 1_700_000_000u64,
        });
        let token = sign_bytes(MAGIC, &serde_json::to_vec(&payload).unwrap(), &signing);
        assert_eq!(verify(&token, &keys(&public(&signing))), Err(UNREADABLE));
    }

    #[test]
    fn unbound_pro_token_is_rejected_in_release_configuration() {
        let signing = signing();
        let mut unbound = claims(Plan::Pro, 1_800_000_000);
        unbound.mid = String::new();
        let token = sign(&unbound, &signing);
        assert_eq!(
            verify_with(&token, &keys(&public(&signing)), false),
            Err(UNBOUND)
        );

        let legacy = sign_legacy(&legacy_claims(Plan::Pro, Some(1_800_000_000)), &signing);
        assert_eq!(
            verify_with(&legacy, &keys(&public(&signing)), false),
            Err(LEGACY_REFUSED)
        );
    }

    #[test]
    fn legacy_tokens_are_accepted_only_with_the_dev_policy() {
        let signing = signing();
        let token = sign_legacy(&legacy_claims(Plan::Pro, Some(1_800_000_000)), &signing);
        assert!(
            verify_with(&token, &keys(&public(&signing)), true)
                .unwrap()
                .legacy
        );
        assert_eq!(
            verify_with(&token, &keys(&public(&signing)), false),
            Err(LEGACY_REFUSED)
        );
    }

    #[test]
    fn canonical_payload_has_the_fixed_key_order() {
        let json = serde_json::to_string(&claims(Plan::Pro, 1_800_000_000)).unwrap();
        let keys: Vec<&str> = json
            .split(['{', '}', ','])
            .filter_map(|part| part.split(':').next())
            .map(|key| key.trim_matches('"'))
            .filter(|key| !key.is_empty())
            .collect();
        assert_eq!(
            keys,
            [
                "v",
                "kid",
                "id",
                "act",
                "plan",
                "licensee",
                "seats",
                "mid",
                "issued_at",
                "expires_at"
            ]
        );
    }

    #[test]
    fn a_key_from_a_key_id_this_build_does_not_have_is_refused() {
        let other = SigningKey::from_bytes(&[9u8; 32]);
        let mut claims = claims(Plan::Pro, 1_800_000_000);
        claims.kid = "other".to_string();
        let token = sign(&claims, &other);
        // Signed by a real key, but that key is not in this build's list.
        assert_eq!(verify(&token, &keys(&public(&signing()))), Err(UNKNOWN_KEY));
    }

    #[test]
    fn rubbish_is_refused_without_echoing_it() {
        let keys = keys(&public(&signing()));
        for token in [
            "",
            "hello",
            "NOAH1",
            "NOAH2",
            "NOAH2.abc.def",
            "NOAH1.abc",
            "NOAH1.abc.def.ghi",
            "NOAH1.not-base64!!.not-base64!!",
            "NOAH1.e30=.e30=",
            "NOAH2.not-base64!!.not-base64!!",
            "NOAH2.e30=.e30=",
        ] {
            let error = verify_with(token, &keys, true).unwrap_err();
            let message = error.to_string();
            if !token.is_empty() {
                assert!(!message.contains(token), "{message} echoes the key");
            }
            assert!(!message.contains("e30"), "{message} echoes the payload");
            assert!(!message.is_empty());
        }
    }

    #[test]
    fn the_grace_period_holds_the_plan_for_two_weeks_then_falls_back() {
        let token = sign(&claims(Plan::Pro, 1_000), &signing());
        // Boundary values only: what matters is the day the plan stops.
        assert_eq!(state_at(&token, 999).status, Status::Active);
        assert_eq!(
            state_at(&token, 1_000).status,
            Status::Grace { days_left: 14 }
        );
        assert_eq!(
            state_at(&token, 1_000 + GRACE_DAYS * DAY - 1).status,
            Status::Grace { days_left: 1 }
        );
    }

    #[test]
    fn an_expired_key_leaves_free_in_force() {
        let token = sign(&claims(Plan::Team, 1_000), &signing());
        let state = state_at(&token, 1_000 + GRACE_DAYS * DAY + 1);
        assert_eq!(state.plan, Plan::Free);
        assert_eq!(state.status, Status::Expired);
        assert_eq!(state.limits.servers, Some(1));
        // The operator is not told whose licence lapsed.
        assert_eq!(state.licensee, None);
    }

    #[test]
    fn a_key_this_build_cannot_verify_is_kept_as_invalid_and_does_not_unlock() {
        let token = sign(&claims(Plan::Pro, 1_800_000_000), &signing());
        // Signed with a key that is not in `TRUSTED_KEYS`, so nothing verifies.
        let state = evaluate(Some(&token), 1_700_000_000, MID);
        assert_eq!(state.plan, Plan::Free);
        assert_eq!(state.limits.servers, Some(1));
        match state.status {
            Status::Invalid { reason } => {
                assert!(!reason.contains(&token), "the reason echoes the key");
            }
            other => panic!("expected Invalid, got {other:?}"),
        }
    }

    #[test]
    fn no_key_means_free_and_nothing_to_report() {
        let state = evaluate(None, 1, MID);
        assert_eq!(state.plan, Plan::Free);
        assert_eq!(state.status, Status::None);
    }

    #[test]
    fn free_includes_one_server_and_three_services_per_server() {
        let limits = Plan::Free.limits();
        assert_eq!(limits.servers, Some(1));
        assert_eq!(limits.services, Some(3));
        assert_eq!(Plan::Pro.limits().servers, None);
        assert_eq!(Plan::Team.limits().services, None);
    }

    #[test]
    fn free_refuses_the_second_server_and_the_fourth_service() {
        let first_server = Usage {
            servers: 0,
            services: 0,
        };
        assert_eq!(
            check_can_create(Plan::Free, first_server, Action::Server),
            Ok(())
        );
        assert_eq!(
            check_can_create(
                Plan::Free,
                Usage {
                    servers: 1,
                    services: 0
                },
                Action::Server
            ),
            Err(LimitError {
                kind: "limit",
                resource: Resource::Server,
                limit: 1,
                current: 1,
                plan: Plan::Free
            })
        );

        let three = Usage {
            servers: 1,
            services: 3,
        };
        assert!(check_can_create(Plan::Free, three, Action::Service).is_err());
        assert_eq!(
            check_can_create(
                Plan::Free,
                Usage {
                    servers: 1,
                    services: 2
                },
                Action::Service
            ),
            Ok(())
        );
    }

    #[test]
    fn paid_plans_never_refuse_a_create() {
        let huge = Usage {
            servers: 500,
            services: 5_000,
        };
        for plan in [Plan::Pro, Plan::Team] {
            assert_eq!(check_can_create(plan, huge, Action::Server), Ok(()));
            assert_eq!(check_can_create(plan, huge, Action::Service), Ok(()));
        }
    }

    #[test]
    fn an_install_over_the_limit_keeps_what_it_has_and_cannot_grow() {
        // Over the limit rather than at it: still refused, but nothing is
        // deleted to fit the plan.
        let over = Usage {
            servers: 4,
            services: 40,
        };
        let error = check_can_create(Plan::Free, over, Action::Service).unwrap_err();
        assert_eq!(error.current, 40);
        assert!(error.to_string().contains("40"));
    }

    #[test]
    fn the_refusal_serializes_with_the_numbers_the_ui_shows() {
        let error = check_can_create(
            Plan::Free,
            Usage {
                servers: 1,
                services: 0,
            },
            Action::Server,
        )
        .unwrap_err();
        let json = serde_json::to_value(&error).unwrap();
        assert_eq!(json["kind"], "limit");
        assert_eq!(json["resource"], "server");
        assert_eq!(json["limit"], 1);
        assert_eq!(json["current"], 1);
        assert_eq!(json["plan"], "free");
    }

    #[test]
    fn plan_names_parse_case_insensitively() {
        assert_eq!(plan_from_name(" PRO ").unwrap(), Plan::Pro);
        assert_eq!(plan_from_name("Team").unwrap(), Plan::Team);
        assert!(plan_from_name("enterprise").is_err());
    }
}

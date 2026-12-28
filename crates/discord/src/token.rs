// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The sign-in: OAuth2 with PKCE for a public client, so there is no secret of the application.
//! Nothing here has `Debug`, so no token gets into a log or a crash report by accident.

use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ureq::Agent;
use ureq::tls::TlsConfig;
use usrdeck_core::file::Problem;
use usrdeck_core::file::kinds::SIGN_IN;

pub const DISCORD: &str = "https://discord.com/api/oauth2";
const PATIENCE: Duration = Duration::from_secs(15);
const LARGEST: u64 = 64 * 1024;
/// Discord wants this address only from applications that registered one, see `exchange`.
const ADDRESS: &str = "http://127.0.0.1";
/// A token that ends within this time is replaced first.
const SPARE: u64 = 24 * 60 * 60;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Token {
    /// The application that it was made for.
    pub application: String,
    pub access: String,
    refresh: String,
    /// Seconds since 1970.
    expires: u64,
    /// What Discord has granted. Empty in files from before this was kept.
    #[serde(default)]
    scopes: Vec<String>,
}

impl Token {
    pub fn is_old(&self) -> bool {
        self.expires < now() + SPARE
    }

    pub fn has(&self, scope: &str) -> bool {
        self.scopes.iter().any(|one| one == scope)
    }
}

fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default().as_secs()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The sign-in is over: it ran out, or somebody took it back.
    Over,
    /// "Public Client" is off.
    NotPublic,
    /// Discord cannot be reached, or has a problem of its own.
    Offline,
    Other,
}

/// A random text for one sign-in, and its hash for Discord.
pub fn challenge() -> Option<(String, String)> {
    let mut bytes = [0; 32];
    SystemRandom::new().fill(&mut bytes).ok()?;
    let verifier = URL_SAFE_NO_PAD.encode(bytes);
    let challenge = hash(&verifier);
    Some((verifier, challenge))
}

fn hash(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()))
}

static AGENT: LazyLock<Agent> = LazyLock::new(|| {
    #[expect(
        deprecated,
        reason = "the other one needs a C compiler and more than doubles the build"
    )]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = TlsConfig::builder()
        .unversioned_rustls_crypto_provider(provider)
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .https_only(!cfg!(test))
        // A token is not sent on to other addresses.
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent("usrdeck")
        .timeout_global(Some(PATIENCE))
        .build()
        .into()
});

fn post(address: &str, form: &[(&str, &str)]) -> Result<(u16, Value), Refusal> {
    let reply = AGENT.post(address).send_form(form.iter().copied());
    let mut reply = reply.map_err(|_| Refusal::Offline)?;
    let body = reply.body_mut().with_config().limit(LARGEST).read_to_vec();
    let body = body.map_err(|_| Refusal::Offline)?;
    let body = serde_json::from_slice(&body).unwrap_or_default();
    Ok((reply.status().as_u16(), body))
}

fn refusal(status: u16, body: &Value) -> Refusal {
    match (status, body["error"].as_str()) {
        (429 | 500.., _) => Refusal::Offline,
        (_, Some("invalid_grant")) => Refusal::Over,
        (_, Some("invalid_client" | "unauthorized_client")) => Refusal::NotPublic,
        _ => Refusal::Other,
    }
}

/// `asked` counts when the answer names no scopes, which by the standard means that all of them
/// are granted.
fn token(application: &str, body: &Value, asked: &[String]) -> Result<Token, Refusal> {
    let get = |key: &str| {
        let text = body[key].as_str().filter(|text| !text.is_empty());
        text.map(String::from).ok_or(Refusal::Other)
    };
    Ok(Token {
        application: application.into(),
        access: get("access_token")?,
        refresh: get("refresh_token")?,
        expires: now().saturating_add(body["expires_in"].as_u64().unwrap_or(0)),
        scopes: match body["scope"].as_str() {
            Some(scopes) => scopes.split_whitespace().map(String::from).collect(),
            None => asked.to_vec(),
        },
    })
}

/// Turns the code of a sign-in into tokens. The local connection asks for no redirect address, so
/// none is sent. Discord does not say whether it wants one here, so if it does, it gets the one
/// that the guide tells to enter.
pub fn exchange(
    server: &str,
    application: &str,
    code: &str,
    verifier: &str,
    scopes: &[String],
) -> Result<Token, Refusal> {
    let address = format!("{server}/token");
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("client_id", application),
        ("code", code),
        ("code_verifier", verifier),
    ];
    let (mut status, mut body) = post(&address, &form)?;
    if status == 400 && body.to_string().contains("redirect") {
        form.push(("redirect_uri", ADDRESS));
        (status, body) = post(&address, &form)?;
    }
    if status != 200 {
        return Err(refusal(status, &body));
    }
    token(application, &body, scopes)
}

pub fn refresh(server: &str, old: &Token) -> Result<Token, Refusal> {
    let form = [
        ("grant_type", "refresh_token"),
        ("client_id", old.application.as_str()),
        ("refresh_token", old.refresh.as_str()),
    ];
    let (status, body) = post(&format!("{server}/token"), &form)?;
    if status != 200 {
        return Err(refusal(status, &body));
    }
    token(&old.application, &body, &old.scopes)
}

/// Ends the sign-in at Discord, for all tokens of it.
pub fn revoke(server: &str, old: &Token) -> bool {
    let form = [
        ("client_id", old.application.as_str()),
        ("token", old.refresh.as_str()),
        ("token_type_hint", "refresh_token"),
    ];
    let reply = post(&format!("{server}/token/revoke"), &form);
    reply.is_ok_and(|(status, _)| status == 200)
}

/// Where the tokens are kept.
pub struct Safe {
    file: PathBuf,
    pub token: Option<Token>,
    /// Why the file cannot be used, for the log.
    pub problem: Option<String>,
}

impl Safe {
    pub fn open(file: PathBuf) -> Self {
        let (token, problem) = match SIGN_IN.load(&file) {
            Ok(token) => (Some(token), None),
            Err(Problem::Missing) => (None, None),
            // The text of the parser could have a part of a token in it.
            Err(Problem::Broken(_)) => (None, Some("The saved sign-in is broken".into())),
            Err(problem) => (None, Some(format!("The saved sign-in: {problem}"))),
        };
        Self {
            file,
            token,
            problem,
        }
    }

    pub fn put(&mut self, token: Token) -> Result<(), String> {
        SIGN_IN.save(&self.file, self.token.insert(token))
    }

    pub fn take(&mut self) -> Option<Token> {
        let _ = SIGN_IN.remove(&self.file);
        self.token.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[test]
    fn the_challenge_is_the_one_of_the_standard() {
        // From RFC 7636, appendix B.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let expected = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert_eq!(hash(verifier), expected);
        let (one, _) = challenge().unwrap();
        let (two, _) = challenge().unwrap();
        assert!(one != two && one.len() == 43);
    }

    #[test]
    fn the_file_is_private() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("state/discord.json");
        let mut safe = Safe::open(file.clone());
        assert!(safe.token.is_none());
        let body = json!({"access_token": "a", "refresh_token": "r", "expires_in": 604_800});
        let new = token("1", &body, &[]).ok().unwrap();
        assert!(!new.is_old());
        safe.put(new.clone()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert!(usrdeck_core::file::is_only_ours(&file).unwrap());
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
        let mut again = Safe::open(file.clone());
        assert!(again.token == Some(new));
        again.take();
        assert!(!file.exists() && again.token.is_none());
    }

    #[test]
    fn a_newer_sign_in_stays() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("discord.json");
        let newer = r#"{"format":99,"app":"99-rwx"}"#;
        fs::write(&file, newer).unwrap();
        let mut safe = Safe::open(file.clone());
        assert!(safe.token.is_none());
        assert!(safe.problem.take().unwrap().contains("newer version"));
        let body = json!({"access_token": "a", "refresh_token": "r", "expires_in": 604_800});
        let new = token("1", &body, &[]).ok().unwrap();
        assert!(safe.put(new).unwrap_err().contains("newer version"));
        safe.take();
        assert_eq!(fs::read_to_string(&file).unwrap(), newer);
    }

    #[test]
    fn scopes_are_the_granted_ones() {
        let asked = ["rpc".to_string(), "rpc.video.write".to_string()];
        let mut body = json!({"access_token": "a", "refresh_token": "r"});
        let all = token("1", &body, &asked).ok().unwrap();
        assert!(all.has("rpc") && all.has("rpc.video.write"));
        body["scope"] = json!("rpc rpc.voice.read");
        let less = token("1", &body, &asked).ok().unwrap();
        assert!(less.has("rpc.voice.read") && !less.has("rpc.video.write"));
    }

    #[test]
    fn refusals() {
        let of = |status, error: &str| refusal(status, &json!({"error": error}));
        assert_eq!(of(400, "invalid_grant"), Refusal::Over);
        assert_eq!(of(401, "invalid_client"), Refusal::NotPublic);
        assert_eq!(of(503, "invalid_grant"), Refusal::Offline);
        assert_eq!(refusal(302, &Value::Null), Refusal::Other);
        assert!(token("1", &json!({"access_token": "a"}), &[]).is_err());
    }
}

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use keyring::Entry;
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::{Mutex as StdMutex, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use url::Url;

static ACTIVE_OAUTH_CANCEL: OnceLock<StdMutex<Option<oneshot::Sender<()>>>> = OnceLock::new();

use crate::providers::ProviderError;

const SERVICE_NAME: &str = "com.dynamicisland.music";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredToken {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at_unix: i64,
    pub client_id: Option<String>,
}

impl StoredToken {
    pub fn is_expired(&self) -> bool {
        let now = chrono::Utc::now().timestamp();
        // Refresh 60 seconds early to avoid race conditions
        self.expires_at_unix > 0 && now >= (self.expires_at_unix - 60)
    }
}

fn secrets_file_path() -> std::path::PathBuf {
    let mut dir = dirs::data_local_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
    dir.push("DynamicIslandMusic");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("secrets.json")
}

fn read_secrets_map() -> std::collections::HashMap<String, String> {
    let path = secrets_file_path();
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn write_secrets_map(map: &std::collections::HashMap<String, String>) -> Result<(), ProviderError> {
    let path = secrets_file_path();
    let json = serde_json::to_string_pretty(map)
        .map_err(|e| ProviderError::Auth(format!("Secrets serialize failed: {}", e)))?;
    std::fs::write(&path, json)
        .map_err(|e| ProviderError::Auth(format!("Secrets file write failed: {}", e)))
}

pub fn save_secret(account: &str, value: &str) -> Result<(), ProviderError> {
    // Save to OS keyring (best-effort) AND local app-data secrets.json so it never silently fails
    let keyring_ok = Entry::new(SERVICE_NAME, account)
        .and_then(|e| e.set_password(value))
        .is_ok();
    let mut map = read_secrets_map();
    map.insert(account.to_string(), value.to_string());
    let file_res = write_secrets_map(&map);
    if keyring_ok || file_res.is_ok() {
        Ok(())
    } else {
        file_res
    }
}

pub fn load_secret(account: &str) -> Option<String> {
    if let Ok(entry) = Entry::new(SERVICE_NAME, account) {
        if let Ok(val) = entry.get_password() {
            if !val.trim().is_empty() {
                return Some(val);
            }
        }
    }
    read_secrets_map()
        .get(account)
        .cloned()
        .filter(|v| !v.trim().is_empty())
}

pub fn delete_secret(account: &str) -> Result<(), ProviderError> {
    if let Ok(entry) = Entry::new(SERVICE_NAME, account) {
        let _ = entry.delete_credential();
    }
    let mut map = read_secrets_map();
    map.remove(account);
    let _ = write_secrets_map(&map);
    Ok(())
}

pub fn save_token(account: &str, token: &StoredToken) -> Result<(), ProviderError> {
    let json = serde_json::to_string(token)
        .map_err(|e| ProviderError::Auth(format!("Token serialize failed: {}", e)))?;
    save_secret(account, &json)
}

pub fn load_token(account: &str) -> Option<StoredToken> {
    let raw = load_secret(account)?;
    serde_json::from_str(&raw).ok()
}

/// Generates a standards-compliant OAuth2 PKCE (code_verifier, code_challenge) pair.
pub fn generate_pkce_pair() -> (String, String) {
    let mut bytes = [0u8; 64];
    rand::thread_rng().fill(&mut bytes);
    let verifier = URL_SAFE_NO_PAD.encode(bytes);
    let digest = Sha256::digest(verifier.as_bytes());
    let challenge = URL_SAFE_NO_PAD.encode(digest);
    (verifier, challenge)
}

/// Starts an ephemeral one-shot localhost HTTP listener ONLY for the OAuth2 callback,
/// extracts the `code` query parameter, returns a clean auto-closing HTML confirmation,
/// and immediately drops/closes the TCP listener.
pub async fn wait_for_oauth_callback(
    port: u16,
    expected_state: &str,
    timeout_secs: u64,
) -> Result<String, ProviderError> {
    // Cancel any previous pending OAuth listener so port is freed immediately
    let (cancel_tx, mut cancel_rx) = oneshot::channel::<()>();
    {
        let lock = ACTIVE_OAUTH_CANCEL.get_or_init(|| StdMutex::new(None));
        if let Ok(mut guard) = lock.lock() {
            if let Some(prev) = guard.take() {
                let _ = prev.send(());
            }
            *guard = Some(cancel_tx);
        }
    }
    tokio::time::sleep(Duration::from_millis(80)).await;

    let addr = format!("127.0.0.1:{}", port);
    let listener = TcpListener::bind(&addr)
        .await
        .map_err(|e| ProviderError::Auth(format!("Failed to bind OAuth callback {}: {}", addr, e)))?;

    let accept_future = async {
        let (mut socket, _) = tokio::select! {
            res = listener.accept() => {
                res.map_err(|e| ProviderError::Auth(format!("OAuth accept failed: {}", e)))?
            }
            _ = &mut cancel_rx => {
                return Err(ProviderError::Auth("Replaced by a newer login attempt".to_string()));
            }
        };

        let mut buf = [0u8; 4096];
        let n = socket
            .read(&mut buf)
            .await
            .map_err(|e| ProviderError::Auth(format!("OAuth read failed: {}", e)))?;

        let request = String::from_utf8_lossy(&buf[..n]);
        let first_line = request.lines().next().unwrap_or("");
        let path = first_line.split_whitespace().nth(1).unwrap_or("/");

        let full_url = format!("http://127.0.0.1:{}{}", port, path);
        let parsed = Url::parse(&full_url)
            .map_err(|e| ProviderError::Auth(format!("Invalid callback URL: {}", e)))?;

        let mut code = None;
        let mut state = None;
        let mut error = None;

        for (k, v) in parsed.query_pairs() {
            match k.as_ref() {
                "code" => code = Some(v.into_owned()),
                "state" => state = Some(v.into_owned()),
                "error" => error = Some(v.into_owned()),
                _ => {}
            }
        }

        let (status_line, body) = if let Some(err) = error {
            (
                "HTTP/1.1 400 Bad Request",
                format!(
                    "<html><body style='background:#09090b;color:#fff;font-family:sans-serif;text-align:center;padding:48px;'><h2>Authentication Cancelled</h2><p>{}</p><p>You may close this tab.</p></body></html>",
                    err
                ),
            )
        } else if state.as_deref() != Some(expected_state) {
            (
                "HTTP/1.1 400 Bad Request",
                "<html><body style='background:#09090b;color:#fff;font-family:sans-serif;text-align:center;padding:48px;'><h2>State Mismatch</h2><p>OAuth state verification failed. Please retry from Dynamic Island.</p></body></html>".to_string(),
            )
        } else {
            (
                "HTTP/1.1 200 OK",
                "<html><body style='background:#09090b;color:#fff;font-family:sans-serif;text-align:center;padding:48px;'><h2>Connected to Dynamic Island Music</h2><p>Authentication succeeded. You can close this window now.</p><script>setTimeout(()=>window.close(),1200)</script></body></html>".to_string(),
            )
        };

        let response = format!(
            "{}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            status_line,
            body.len(),
            body
        );
        let _ = socket.write_all(response.as_bytes()).await;
        let _ = socket.shutdown().await;

        if state.as_deref() != Some(expected_state) {
            return Err(ProviderError::Auth("OAuth state mismatch".to_string()));
        }

        code.ok_or_else(|| ProviderError::Auth("Missing OAuth authorization code".to_string()))
    };

    tokio::time::timeout(Duration::from_secs(timeout_secs), accept_future)
        .await
        .map_err(|_| ProviderError::Auth("OAuth login timed out".to_string()))?
}

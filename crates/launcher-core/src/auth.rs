//! Microsoft account sign-in for Minecraft, using the OAuth device code flow.
//!
//! Why device code: the user signs in on microsoft.com/link in their normal
//! browser. No custom URI scheme is registered, no local web server, so we
//! never interfere with other apps' sign-in (the GDLauncher problem).
//!
//! Chain: Microsoft (MSA) -> Xbox Live -> XSTS -> Minecraft services.

use crate::http::{net_err, Http};
use crate::launch::Session;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;

const MSA_DEVICE: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
const MSA_TOKEN: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const XBL_AUTH: &str = "https://user.auth.xboxlive.com/user/authenticate";
const XSTS_AUTH: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
const MC_LOGIN: &str = "https://api.minecraftservices.com/authentication/login_with_xbox";
const MC_ENTITLEMENTS: &str = "https://api.minecraftservices.com/entitlements/mcstore";
const MC_PROFILE: &str = "https://api.minecraftservices.com/minecraft/profile";
const SCOPE: &str = "XboxLive.signin offline_access";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct MsaToken { access_token: String, refresh_token: Option<String>, expires_in: u64 }

#[derive(Debug, Deserialize)]
struct MsaError { error: String, error_description: Option<String> }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Skin { pub id: String, pub state: String, pub url: String, pub variant: Option<String> }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile { pub id: String, pub name: String, #[serde(default)] pub skins: Vec<Skin> }

/// Everything we persist for an account. `refresh_token` and `mc_token`
/// belong in the OS keychain; the app layer handles that.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub profile: Profile,
    pub xuid: Option<String>,
    pub refresh_token: String,
    pub mc_token: String,
    pub mc_expires_at: chrono::DateTime<chrono::Utc>,
}

impl Account {
    pub fn session(&self) -> Session {
        Session { username: self.profile.name.clone(), uuid: self.profile.id.clone(), access_token: self.mc_token.clone(), xuid: self.xuid.clone() }
    }
    pub fn needs_refresh(&self) -> bool {
        self.mc_expires_at - chrono::Utc::now() < chrono::Duration::minutes(10)
    }
}

pub struct Authenticator { http: Http, client_id: String }

impl Authenticator {
    pub fn new(http: Http, client_id: impl Into<String>) -> Self { Authenticator { http, client_id: client_id.into() } }

    pub async fn start_device_code(&self) -> Result<DeviceCode> {
        let resp = self.http.client.post(MSA_DEVICE)
            .form(&[("client_id", self.client_id.as_str()), ("scope", SCOPE)])
            .send().await.map_err(|e| net_err(MSA_DEVICE, e))?;
        let resp = Http::check(MSA_DEVICE, resp).await?;
        resp.json().await.map_err(|e| net_err(MSA_DEVICE, e))
    }

    /// Poll until the user finishes signing in (or the code expires),
    /// then complete the whole chain.
    pub async fn finish_device_code(&self, dc: &DeviceCode) -> Result<Account> {
        let deadline = std::time::Instant::now() + Duration::from_secs(dc.expires_in);
        let mut interval = dc.interval.max(1);
        let msa = loop {
            tokio::time::sleep(Duration::from_secs(interval)).await;
            if std::time::Instant::now() > deadline {
                return Err(Error::Auth("The sign-in code expired. Start again and finish within 15 minutes.".into()));
            }
            let resp = self.http.client.post(MSA_TOKEN)
                .form(&[
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                    ("client_id", self.client_id.as_str()),
                    ("device_code", dc.device_code.as_str()),
                ])
                .send().await.map_err(|e| net_err(MSA_TOKEN, e))?;
            if resp.status().is_success() {
                break resp.json::<MsaToken>().await.map_err(|e| net_err(MSA_TOKEN, e))?;
            }
            let err: MsaError = resp.json().await.map_err(|e| net_err(MSA_TOKEN, e))?;
            match err.error.as_str() {
                "authorization_pending" => continue,
                "slow_down" => { interval += 5; continue; }
                "authorization_declined" => return Err(Error::Auth("Sign-in was cancelled.".into())),
                "expired_token" => return Err(Error::Auth("The sign-in code expired. Start again.".into())),
                _ => return Err(Error::Auth(err.error_description.unwrap_or(err.error))),
            }
        };
        self.complete(msa).await
    }

    pub async fn refresh(&self, account: &Account) -> Result<Account> {
        let resp = self.http.client.post(MSA_TOKEN)
            .form(&[
                ("grant_type", "refresh_token"),
                ("client_id", self.client_id.as_str()),
                ("refresh_token", account.refresh_token.as_str()),
                ("scope", SCOPE),
            ])
            .send().await.map_err(|e| net_err(MSA_TOKEN, e))?;
        if !resp.status().is_success() {
            return Err(Error::Auth(format!("{} needs to sign in again.", account.profile.name)));
        }
        let msa: MsaToken = resp.json().await.map_err(|e| net_err(MSA_TOKEN, e))?;
        self.complete(msa).await
    }

    async fn post_json(&self, url: &str, body: serde_json::Value) -> Result<reqwest::Response> {
        self.http.client.post(url).header("Accept", "application/json").json(&body)
            .send().await.map_err(|e| net_err(url, e))
    }

    async fn complete(&self, msa: MsaToken) -> Result<Account> {
        // Xbox Live
        let resp = self.post_json(XBL_AUTH, json!({
            "Properties": { "AuthMethod": "RPS", "SiteName": "user.auth.xboxlive.com", "RpsTicket": format!("d={}", msa.access_token) },
            "RelyingParty": "http://auth.xboxlive.com", "TokenType": "JWT"
        })).await?;
        let xbl: serde_json::Value = Http::check(XBL_AUTH, resp).await?.json().await.map_err(|e| net_err(XBL_AUTH, e))?;
        let xbl_token = xbl["Token"].as_str().ok_or_else(|| Error::Auth("Xbox Live didn't return a token.".into()))?;
        let uhs = xbl["DisplayClaims"]["xui"][0]["uhs"].as_str().unwrap_or_default().to_string();

        // XSTS
        let resp = self.post_json(XSTS_AUTH, json!({
            "Properties": { "SandboxId": "RETAIL", "UserTokens": [xbl_token] },
            "RelyingParty": "rp://api.minecraftservices.com/", "TokenType": "JWT"
        })).await?;
        if resp.status().as_u16() == 401 {
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            return Err(Error::Auth(xsts_message(body["XErr"].as_u64().unwrap_or(0))));
        }
        let xsts: serde_json::Value = Http::check(XSTS_AUTH, resp).await?.json().await.map_err(|e| net_err(XSTS_AUTH, e))?;
        let xsts_token = xsts["Token"].as_str().ok_or_else(|| Error::Auth("Xbox Live didn't return a token.".into()))?;
        let xuid = xsts["DisplayClaims"]["xui"][0]["xid"].as_str().map(str::to_string);

        // Minecraft
        let resp = self.post_json(MC_LOGIN, json!({ "identityToken": format!("XBL3.0 x={uhs};{xsts_token}") })).await?;
        if resp.status().as_u16() == 403 {
            return Err(Error::Auth(
                "Minecraft rejected this app's sign-in. The launcher's Azure app hasn't been approved by Mojang yet.".into()));
        }
        let mc: serde_json::Value = Http::check(MC_LOGIN, resp).await?.json().await.map_err(|e| net_err(MC_LOGIN, e))?;
        let mc_token = mc["access_token"].as_str().ok_or_else(|| Error::Auth("Minecraft didn't return a token.".into()))?.to_string();
        let expires = mc["expires_in"].as_i64().unwrap_or(86400);

        // Ownership check, then profile.
        let resp = self.http.client.get(MC_PROFILE).bearer_auth(&mc_token).send().await.map_err(|e| net_err(MC_PROFILE, e))?;
        if resp.status().as_u16() == 404 {
            let owns = self.owns_game(&mc_token).await.unwrap_or(false);
            return Err(Error::Auth(if owns {
                "This account owns Minecraft but hasn't picked a username yet. Set one at minecraft.net, then try again.".into()
            } else {
                "This Microsoft account doesn't own Minecraft: Java Edition.".into()
            }));
        }
        let profile: Profile = Http::check(MC_PROFILE, resp).await?.json().await.map_err(|e| net_err(MC_PROFILE, e))?;

        Ok(Account {
            profile, xuid,
            refresh_token: msa.refresh_token.unwrap_or_default(),
            mc_token,
            mc_expires_at: chrono::Utc::now() + chrono::Duration::seconds(expires),
        })
        .inspect(|_a| { let _ = msa.expires_in; })
    }

    async fn owns_game(&self, mc_token: &str) -> Result<bool> {
        let resp = self.http.client.get(MC_ENTITLEMENTS).bearer_auth(mc_token).send().await.map_err(|e| net_err(MC_ENTITLEMENTS, e))?;
        let v: serde_json::Value = Http::check(MC_ENTITLEMENTS, resp).await?.json().await.map_err(|e| net_err(MC_ENTITLEMENTS, e))?;
        Ok(v["items"].as_array().is_some_and(|a| !a.is_empty()))
    }
}

fn xsts_message(code: u64) -> String {
    match code {
        2148916233 => "This Microsoft account has no Xbox profile yet. Sign in once at xbox.com to create one, then try again.".into(),
        2148916235 => "Xbox Live isn't available in this account's country.".into(),
        2148916236 | 2148916237 => "This account needs adult verification on xbox.com first.".into(),
        2148916238 => "This is a child account. An adult needs to add it to a Microsoft family group first.".into(),
        _ => format!("Xbox Live refused the sign-in (code {code})."),
    }
}

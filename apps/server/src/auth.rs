//! Only the profile returned by Mojang over HTTPS can pass admission.
use minerust_protocol::login::{LoginStart, Property};
use reqwest::{Client, StatusCode, redirect::Policy};
use serde::Deserialize;
use std::time::Duration;
use uuid::Uuid;

const HAS_JOINED: &str = "https://sessionserver.mojang.com/session/minecraft/hasJoined";
const RESPONSE_LIMIT: usize = 64 * 1024;

#[derive(Deserialize)]
pub struct Profile {
    pub id: Uuid,
    pub name: String,
    pub properties: Vec<Property>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Unverified,
    Unavailable,
    InvalidProfile,
    Forbidden,
}

pub struct Sessions {
    client: Client,
    allowed: Vec<Uuid>,
    #[cfg(test)]
    endpoint: String,
}

impl Sessions {
    pub fn new(allowed: Vec<Uuid>) -> Result<Self, reqwest::Error> {
        let client = Client::builder()
            .https_only(true)
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(10))
            .build()?;
        Ok(Self {
            client,
            allowed,
            #[cfg(test)]
            endpoint: HAS_JOINED.to_owned(),
        })
    }

    #[cfg(test)]
    pub fn fixture(allowed: Vec<Uuid>, addr: std::net::SocketAddr) -> Self {
        assert!(addr.ip().is_loopback());
        Self {
            client: Client::builder()
                .no_proxy()
                .redirect(Policy::none())
                .build()
                .unwrap(),
            allowed,
            endpoint: format!("http://{addr}/session/minecraft/hasJoined"),
        }
    }

    pub async fn verify(&self, start: &LoginStart, session: &str) -> Result<Profile, Failure> {
        #[cfg(not(test))]
        let endpoint = HAS_JOINED;
        #[cfg(test)]
        let endpoint = &self.endpoint;
        // Never propagate an HTTP error object or URL into logs or packets.
        let mut response = self
            .client
            .get(endpoint)
            .query(&[("username", start.username.as_str()), ("serverId", session)])
            .send()
            .await
            .map_err(|_| Failure::Unavailable)?;
        match response.status() {
            StatusCode::OK => (),
            StatusCode::NO_CONTENT | StatusCode::FORBIDDEN => return Err(Failure::Unverified),
            _ => return Err(Failure::Unavailable),
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Failure::Unavailable)? {
            if chunk.len() > RESPONSE_LIMIT - bytes.len() {
                return Err(Failure::InvalidProfile);
            }
            bytes.extend_from_slice(&chunk);
        }
        let profile: Profile =
            serde_json::from_slice(&bytes).map_err(|_| Failure::InvalidProfile)?;
        if profile.id.is_nil()
            || profile.id.as_u128() != start.uuid
            || !profile.name.eq_ignore_ascii_case(&start.username)
            || profile.properties.len() > 16
        {
            return Err(Failure::InvalidProfile);
        }
        if !self.allowed.contains(&profile.id) {
            return Err(Failure::Forbidden);
        }
        Ok(profile)
    }
}

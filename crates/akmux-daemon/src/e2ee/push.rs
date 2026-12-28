use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use akmux_protocol::*;
use chrono::{DateTime, Timelike, Utc};
use tokio::io::AsyncWriteExt;

use crate::scheduler::Clock;
use crate::storage::DaemonStorage;

const PUSH_DEDUP_WINDOW_SECS: i64 = 5;

#[derive(Clone, Debug)]
pub struct PushRouterConfig
{
    pub enabled: bool,
    /// Optional quiet hours `[start_hour, end_hour)` in UTC (supports wrapping across midnight, e.g. 22..7).
    pub quiet_hours_utc: Option<(u8, u8)>,
    pub muted_task_ids: HashSet<String>,
    pub bridge_http_endpoint: Option<String>,
}

impl Default for PushRouterConfig
{
    fn default() -> Self
    {
        Self {
            enabled: true,
            quiet_hours_utc: None,
            muted_task_ids: HashSet::new(),
            bridge_http_endpoint: None,
        }
    }
}

/// Seam for delivering zero-plaintext `OpaquePushEnvelope`s to an external stateless Push Bridge.
pub trait PushDeliveryTransport: Send + Sync
{
    fn deliver(&self, envelope: &OpaquePushEnvelope);
}

/// Async HTTP/1.1 `POST /push` adapter posting strictly `{ device_push_token, ciphertext_blob }`
/// to an `akmux-relay` / Push Bridge endpoint.
pub struct HttpPushBridgeAdapter
{
    endpoint_url: String,
}

impl HttpPushBridgeAdapter
{
    pub fn new(endpoint_url: String) -> Self
    {
        Self { endpoint_url }
    }
}

impl PushDeliveryTransport for HttpPushBridgeAdapter
{
    fn deliver(&self, envelope: &OpaquePushEnvelope)
    {
        let Ok(parsed) = url::Url::parse(&self.endpoint_url) else {
            return;
        };
        if parsed.scheme() != "http" {
            return;
        }
        let Some(host) = parsed.host_str() else { return };
        let port = parsed.port_or_known_default().unwrap_or(80);
        let path = if parsed.path().is_empty() || parsed.path() == "/" {
            "/push".to_owned()
        } else {
            parsed.path().to_owned()
        };
        let addr = format!("{host}:{port}");
        let host_hdr = format!("{host}:{port}");
        let Ok(body) = serde_json::to_vec(envelope) else { return };
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                if let Ok(Ok(mut stream)) = tokio::time::timeout(std::time::Duration::from_secs(3), tokio::net::TcpStream::connect(&addr)).await {
                    let req = format!(
                        "POST {path} HTTP/1.1\r\nHost: {host_hdr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(req.as_bytes()).await;
                    let _ = stream.write_all(&body).await;
                    let _ = stream.flush().await;
                }
            });
        }
    }
}

/// Zero-plaintext mobile push encryptor & notification router (`PLAN.md` Step 3.6).
pub struct PushNotifier
{
    config: Mutex<PushRouterConfig>,
    recent_dedup: Mutex<HashMap<String, DateTime<Utc>>>,
    emitted: Mutex<Vec<OpaquePushEnvelope>>,
    transport: Mutex<Option<Arc<dyn PushDeliveryTransport>>>,
}

impl Default for PushNotifier
{
    fn default() -> Self
    {
        Self::new(PushRouterConfig::default())
    }
}

impl PushNotifier
{
    pub fn new(config: PushRouterConfig) -> Self
    {
        let transport: Option<Arc<dyn PushDeliveryTransport>> = config
            .bridge_http_endpoint
            .clone()
            .map(|url| Arc::new(HttpPushBridgeAdapter::new(url)) as Arc<dyn PushDeliveryTransport>);
        Self {
            config: Mutex::new(config),
            recent_dedup: Mutex::new(HashMap::new()),
            emitted: Mutex::new(Vec::new()),
            transport: Mutex::new(transport),
        }
    }

    pub fn set_http_bridge(&self, endpoint_url: String)
    {
        if let Ok(mut cfg) = self.config.lock() {
            cfg.bridge_http_endpoint = Some(endpoint_url.clone());
        }
        if let Ok(mut tr) = self.transport.lock() {
            *tr = Some(Arc::new(HttpPushBridgeAdapter::new(endpoint_url)));
        }
    }

    pub fn clear_http_bridge(&self)
    {
        if let Ok(mut cfg) = self.config.lock() {
            cfg.bridge_http_endpoint = None;
        }
        if let Ok(mut tr) = self.transport.lock() {
            *tr = None;
        }
    }

    pub fn set_transport(&self, transport: Arc<dyn PushDeliveryTransport>)
    {
        if let Ok(mut tr) = self.transport.lock() {
            *tr = Some(transport);
        }
    }

    pub fn update_config<F: FnOnce(&mut PushRouterConfig)>(&self, f: F)
    {
        if let Ok(mut cfg) = self.config.lock() {
            f(&mut cfg);
        }
    }

    pub fn drain_emitted(&self) -> Vec<OpaquePushEnvelope>
    {
        self.emitted.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default()
    }

    pub fn is_quiet_hour(now: DateTime<Utc>, quiet_hours_utc: Option<(u8, u8)>) -> bool
    {
        let Some((start, end)) = quiet_hours_utc else {
            return false;
        };
        let hour = now.hour() as u8;
        if start == end {
            return false;
        }
        if start < end {
            hour >= start && hour < end
        } else {
            hour >= start || hour < end
        }
    }

    /// Routes & locally encrypts a notification payload for every registered mobile device.
    /// Guarantees zero plaintext metadata enters any emitted `OpaquePushEnvelope`.
    #[allow(clippy::too_many_arguments)]
    pub fn notify(
        &self,
        storage: &DaemonStorage,
        clock: &dyn Clock,
        host_id: &str,
        host_name: &str,
        event_kind: PushEventKind,
        title: String,
        subtitle: Option<String>,
        thread_id: Option<String>,
        approval_id: Option<String>,
        task_id: Option<&str>,
    ) -> Vec<OpaquePushEnvelope>
    {
        let now = clock.now_utc();
        let cfg = match self.config.lock() {
            Ok(g) => g.clone(),
            Err(_) => return Vec::new(),
        };
        if !cfg.enabled {
            return Vec::new();
        }
        if let Some(tid) = task_id {
            if cfg.muted_task_ids.contains(tid) {
                return Vec::new();
            }
        }
        if Self::is_quiet_hour(now, cfg.quiet_hours_utc) {
            return Vec::new();
        }

        // Deduplicate & debounce rapid identical events within 5 seconds
        let dedup_key = format!("{:?}:{}:{}", event_kind, thread_id.as_deref().unwrap_or(""), approval_id.as_deref().unwrap_or(""));
        if let Ok(mut dedup) = self.recent_dedup.lock() {
            dedup.retain(|_, ts| (now - *ts).num_seconds() < PUSH_DEDUP_WINDOW_SECS);
            if dedup.contains_key(&dedup_key) {
                return Vec::new();
            }
            dedup.insert(dedup_key, now);
        }

        let targets = storage.list_push_targets().unwrap_or_default();
        if targets.is_empty() {
            return Vec::new();
        }

        let payload = PushNotificationPayload {
            host_id: host_id.to_owned(),
            host_name: host_name.to_owned(),
            event_kind,
            title,
            subtitle,
            thread_id,
            approval_id,
            created_at: now.to_rfc3339(),
        };

        let mut envelopes = Vec::new();
        for (_device_id, push_token, push_key_b64) in targets {
            let Ok(key_bytes) = decode_key32_b64url(&push_key_b64) else {
                continue;
            };
            if let Ok(env) = encrypt_push_payload(&key_bytes, push_token, &payload) {
                envelopes.push(env);
            }
        }

        if !envelopes.is_empty() {
            if let Ok(mut log) = self.emitted.lock() {
                if log.len() >= 256 {
                    let drop_n = log.len() - 200;
                    log.drain(..drop_n);
                }
                log.extend(envelopes.clone());
            }
            if let Some(tr) = self.transport.lock().ok().and_then(|g| g.clone()) {
                for env in &envelopes {
                    tr.deliver(env);
                }
            }
        }
        envelopes
    }
}

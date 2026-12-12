use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::time::timeout;
use tokio_tungstenite::{connect_async, tungstenite::Message};

use crate::config::{ActionStep, ResourceBlockConfig};
use crate::error::{Result, TabloomError};

/// Lightweight async Chrome DevTools Protocol (CDP) session client over WebSocket.
/// Multiplexes isolated BrowserContexts (`Target.createBrowserContext`) without ChromeDriver.
pub struct CdpClient {
    ws_url: String,
    timeout_dur: Duration,
    next_id: AtomicU64,
}

impl CdpClient {
    pub fn new(ws_url: impl Into<String>, timeout_ms: u64) -> Self {
        Self {
            ws_url: ws_url.into(),
            timeout_dur: Duration::from_millis(timeout_ms.max(100)),
            next_id: AtomicU64::new(1),
        }
    }

    fn next_msg_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Execute one isolated BrowserContext cycle:
    /// 1. Create isolated BrowserContext (optionally with per-context proxy)
    /// 2. Open target tab & attach session
    /// 3. Apply resource blocking (`Network.setBlockedURLs`) & optional User-Agent override
    /// 4. Navigate to `target_url`
    /// 5. Run optional no-code action recipe steps
    /// 6. Dispose BrowserContext cleanly so zero tabs/RAM leak
    pub async fn run_isolated_tab_cycle(
        &self,
        target_url: &str,
        proxy: Option<&str>,
        user_agent: Option<&str>,
        resource_block: &ResourceBlockConfig,
        recipe: &[ActionStep],
    ) -> Result<()> {
        let (mut ws, _) = timeout(self.timeout_dur, connect_async(&self.ws_url))
            .await
            .map_err(|_| TabloomError::Cdp("connection timed out".to_string()))?
            .map_err(|e| TabloomError::Cdp(format!("websocket connect failed: {e}")))?;

        let mut send_cmd =
            async |method: &str, params: Value, session_id: Option<&str>| -> Result<Value> {
                let id = self.next_msg_id();
                let mut payload = json!({
                    "id": id,
                    "method": method,
                    "params": params,
                });
                if let Some(sid) = session_id {
                    payload["sessionId"] = json!(sid);
                }
                ws.send(Message::Text(payload.to_string().into()))
                    .await
                    .map_err(|e| TabloomError::Cdp(format!("send failed on {method}: {e}")))?;

                loop {
                    let frame = timeout(self.timeout_dur, ws.next())
                        .await
                        .map_err(|_| TabloomError::Cdp(format!("timeout waiting for {method}")))?
                        .ok_or_else(|| TabloomError::Cdp(format!("socket closed during {method}")))?
                        .map_err(|e| TabloomError::Cdp(format!("read error on {method}: {e}")))?;

                    if let Message::Text(txt) = frame {
                        let v: Value = serde_json::from_str(&txt).map_err(|e| {
                            TabloomError::Cdp(format!("invalid JSON from CDP: {e}"))
                        })?;
                        if v.get("id").and_then(Value::as_u64) == Some(id) {
                            if let Some(err) = v.get("error") {
                                return Err(TabloomError::Cdp(format!("{method} error: {err}")));
                            }
                            return Ok(v.get("result").cloned().unwrap_or(Value::Null));
                        }
                    }
                }
            };

        let mut ctx_params = json!({ "disposeOnDetach": true });
        if let Some(p) = proxy {
            ctx_params["proxyServer"] = json!(p);
        }
        let ctx_res = send_cmd("Target.createBrowserContext", ctx_params, None).await?;
        let browser_context_id = ctx_res
            .get("browserContextId")
            .and_then(Value::as_str)
            .ok_or_else(|| TabloomError::Cdp("missing browserContextId".to_string()))?
            .to_string();

        let target_res = send_cmd(
            "Target.createTarget",
            json!({ "url": "about:blank", "browserContextId": browser_context_id }),
            None,
        )
        .await?;
        let target_id = target_res
            .get("targetId")
            .and_then(Value::as_str)
            .ok_or_else(|| TabloomError::Cdp("missing targetId".to_string()))?
            .to_string();

        let attach_res = send_cmd(
            "Target.attachToTarget",
            json!({ "targetId": target_id, "flatten": true }),
            None,
        )
        .await?;
        let session_id = attach_res
            .get("sessionId")
            .and_then(Value::as_str)
            .ok_or_else(|| TabloomError::Cdp("missing sessionId".to_string()))?
            .to_string();

        let patterns = resource_block.to_cdp_patterns();
        if !patterns.is_empty() {
            send_cmd("Network.enable", json!({}), Some(&session_id)).await?;
            send_cmd(
                "Network.setBlockedURLs",
                json!({ "urls": patterns }),
                Some(&session_id),
            )
            .await?;
        }

        if let Some(ua) = user_agent {
            send_cmd(
                "Emulation.setUserAgentOverride",
                json!({ "userAgent": ua }),
                Some(&session_id),
            )
            .await?;
        }

        send_cmd(
            "Page.navigate",
            json!({ "url": target_url }),
            Some(&session_id),
        )
        .await?;

        for step in recipe {
            match step {
                ActionStep::WaitMs { ms } => {
                    tokio::time::sleep(Duration::from_millis(*ms)).await;
                }
                ActionStep::ScrollY { pixels } => {
                    let expr = format!("window.scrollBy(0, {pixels})");
                    send_cmd(
                        "Runtime.evaluate",
                        json!({ "expression": expr }),
                        Some(&session_id),
                    )
                    .await?;
                }
                ActionStep::ClickSelector { selector } => {
                    let sel = serde_json::to_string(selector)
                        .map_err(|e| TabloomError::Serialization(e.to_string()))?;
                    let expr = format!("document.querySelector({sel})?.click()");
                    send_cmd(
                        "Runtime.evaluate",
                        json!({ "expression": expr }),
                        Some(&session_id),
                    )
                    .await?;
                }
                ActionStep::AssertText { text } => {
                    let needle = serde_json::to_string(text)
                        .map_err(|e| TabloomError::Serialization(e.to_string()))?;
                    let expr = format!("(document.body?.innerText || '').includes({needle})");
                    let res = send_cmd(
                        "Runtime.evaluate",
                        json!({ "expression": expr, "returnByValue": true }),
                        Some(&session_id),
                    )
                    .await?;
                    let found = res
                        .get("result")
                        .and_then(|r| r.get("value"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if !found {
                        let _ = send_cmd(
                            "Target.disposeBrowserContext",
                            json!({ "browserContextId": browser_context_id }),
                            None,
                        )
                        .await;
                        return Err(TabloomError::Cdp(format!(
                            "assertion failed: text '{text}' not found"
                        )));
                    }
                }
            }
        }

        let _ = send_cmd(
            "Target.disposeBrowserContext",
            json!({ "browserContextId": browser_context_id }),
            None,
        )
        .await;
        let _ = ws.close(None).await;
        Ok(())
    }
}

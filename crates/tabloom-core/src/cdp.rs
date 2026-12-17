use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio::time::{timeout, timeout_at, Instant};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::{
    connect_async_with_config, tungstenite::Message, MaybeTlsStream, WebSocketStream,
};

use crate::config::{ActionStep, ResourceBlockConfig};
use crate::error::{Result, TabloomError};
use crate::proxy::redact_urls_in_text;

const MAX_CDP_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
const MAX_CDP_FRAME_BYTES: usize = 1024 * 1024;

async fn send_cdp_text(
    ws: &mut WebSocketStream<MaybeTlsStream<TcpStream>>,
    method: &str,
    payload: String,
    timeout_dur: Duration,
) -> Result<()> {
    match timeout(timeout_dur, ws.send(Message::Text(payload.into()))).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(TabloomError::Cdp(redact_urls_in_text(&format!(
            "send failed on {method}: {e}"
        )))),
        Err(_) => Err(TabloomError::Cdp(format!("send timed out on {method}"))),
    }
}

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
        let mut ws_config = WebSocketConfig::default();
        ws_config.max_message_size = Some(MAX_CDP_MESSAGE_BYTES);
        ws_config.max_frame_size = Some(MAX_CDP_FRAME_BYTES);

        let (mut ws, _) = timeout(
            self.timeout_dur,
            connect_async_with_config(&self.ws_url, Some(ws_config), false),
        )
        .await
        .map_err(|_| TabloomError::Cdp("connection timed out".to_string()))?
        .map_err(|e| {
            TabloomError::Cdp(redact_urls_in_text(&format!(
                "websocket connect failed: {e}"
            )))
        })?;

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
                send_cdp_text(&mut ws, method, payload.to_string(), self.timeout_dur).await?;

                let deadline = Instant::now() + self.timeout_dur;
                loop {
                    let frame = timeout_at(deadline, ws.next())
                        .await
                        .map_err(|_| TabloomError::Cdp(format!("timeout waiting for {method}")))?
                        .ok_or_else(|| TabloomError::Cdp(format!("socket closed during {method}")))?
                        .map_err(|e| {
                            TabloomError::Cdp(redact_urls_in_text(&format!(
                                "read error on {method}: {e}"
                            )))
                        })?;

                    if let Message::Text(txt) = frame {
                        let v: Value = serde_json::from_str(&txt).map_err(|e| {
                            TabloomError::Cdp(format!("invalid JSON from CDP: {e}"))
                        })?;
                        if v.get("id").and_then(Value::as_u64) == Some(id) {
                            if let Some(err) = v.get("error") {
                                return Err(TabloomError::Cdp(redact_urls_in_text(&format!(
                                    "{method} error: {err}"
                                ))));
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

        let cycle_result: Result<()> = async {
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

            let nav_res = send_cmd(
                "Page.navigate",
                json!({ "url": target_url }),
                Some(&session_id),
            )
            .await?;
            if let Some(err_text) = nav_res.get("errorText").and_then(Value::as_str) {
                if !err_text.is_empty() {
                    return Err(TabloomError::Cdp(redact_urls_in_text(&format!(
                        "navigation failed: {err_text}"
                    ))));
                }
            }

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
                        let sel = json!(selector).to_string();
                        let expr = format!("document.querySelector({sel})?.click()");
                        send_cmd(
                            "Runtime.evaluate",
                            json!({ "expression": expr }),
                            Some(&session_id),
                        )
                        .await?;
                    }
                    ActionStep::AssertText { text } => {
                        let needle = json!(text).to_string();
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
                            return Err(TabloomError::Cdp(redact_urls_in_text(&format!(
                                "assertion failed: text '{text}' not found"
                            ))));
                        }
                    }
                }
            }
            Ok(())
        }
        .await;

        let _ = send_cmd(
            "Target.disposeBrowserContext",
            json!({ "browserContextId": browser_context_id }),
            None,
        )
        .await;
        let _ = timeout(self.timeout_dur.min(Duration::from_secs(2)), ws.close(None)).await;
        cycle_result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;
    use tokio_tungstenite::{accept_async, connect_async};

    #[tokio::test]
    async fn test_cdp_send_failure_timeout_and_clean_socket_close() {
        // 1. Clean close frame from server -> triggers `socket closed during ...`
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();
            let _ = ws.next().await;
            let _ = ws.close(None).await;
        });

        let client = CdpClient::new(format!("ws://{addr}"), 1_000);
        let err = client
            .run_isolated_tab_cycle(
                "https://example.com",
                None,
                None,
                &ResourceBlockConfig::default(),
                &[],
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("socket closed during"));
        server.await.unwrap();

        // 2. Sending on an already-closed WebSocket -> triggers `send failed on ...`
        let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr2 = listener2.local_addr().unwrap();
        let server2 = tokio::spawn(async move {
            let (stream, _) = listener2.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();
            let _ = ws.next().await;
        });
        let (mut ws, _) = connect_async(format!("ws://{addr2}")).await.unwrap();
        let _ = ws.close(None).await;
        let send_err = send_cdp_text(
            &mut ws,
            "Page.navigate",
            "{}".to_string(),
            Duration::from_secs(1),
        )
        .await
        .unwrap_err();
        assert!(send_err
            .to_string()
            .contains("send failed on Page.navigate"));
        server2.await.unwrap();

        // 3. Zero timeout on send -> triggers `send timed out on ...`
        let listener3 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr3 = listener3.local_addr().unwrap();
        let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
        let server3 = tokio::spawn(async move {
            let (stream, _) = listener3.accept().await.unwrap();
            let _ws = accept_async(stream).await.unwrap();
            let _ = done_rx.await;
        });
        let (mut ws3, _) = connect_async(format!("ws://{addr3}")).await.unwrap();
        let big_payload = "x".repeat(64 * 1024);
        let mut timed_out = false;
        for _ in 0..512 {
            if let Err(e) = send_cdp_text(
                &mut ws3,
                "Page.navigate",
                big_payload.clone(),
                Duration::ZERO,
            )
            .await
            {
                assert!(e.to_string().contains("send timed out on Page.navigate"));
                timed_out = true;
                break;
            }
        }
        assert!(timed_out, "expected send_cdp_text timeout");

        // 4. Page.navigate returning non-empty errorText -> returns redacted Cdp error
        let listener4 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr4 = listener4.local_addr().unwrap();
        let server4 = tokio::spawn(async move {
            let (stream, _) = listener4.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();
            while let Some(Ok(tokio_tungstenite::tungstenite::Message::Text(txt))) = ws.next().await
            {
                let v: Value = serde_json::from_str(&txt).unwrap();
                let id = v["id"].as_u64().unwrap();
                let method = v["method"].as_str().unwrap_or("");
                let result = match method {
                    "Target.createBrowserContext" => json!({ "browserContextId": "ctx-1" }),
                    "Target.createTarget" => json!({ "targetId": "tgt-1" }),
                    "Target.attachToTarget" => json!({ "sessionId": "sess-1" }),
                    "Page.navigate" => json!({ "errorText": "net::ERR_CONNECTION_REFUSED" }),
                    _ => json!({}),
                };
                let resp = json!({ "id": id, "result": result });
                let _ = ws
                    .send(tokio_tungstenite::tungstenite::Message::Text(
                        resp.to_string().into(),
                    ))
                    .await;
                if method == "Target.closeTarget" {
                    break;
                }
            }
        });
        let nav_err = CdpClient::new(format!("ws://{addr4}"), 2_000)
            .run_isolated_tab_cycle(
                "https://example.com",
                None,
                None,
                &ResourceBlockConfig::default(),
                &[],
            )
            .await
            .unwrap_err();
        assert!(nav_err
            .to_string()
            .contains("navigation failed: net::ERR_CONNECTION_REFUSED"));
        server4.await.unwrap();
        let _ = done_tx.send(());
        server3.await.unwrap();
    }
}

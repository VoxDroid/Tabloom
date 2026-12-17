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
use url::Url;

use crate::config::{ActionStep, ResourceBlockConfig};
use crate::error::{Result, TabloomError};
use crate::proxy::{redact_url_credentials, redact_urls_in_text};

const MAX_CDP_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
const MAX_CDP_FRAME_BYTES: usize = 1024 * 1024;

fn validate_target_url(target_url: &str) -> Result<()> {
    let safe_display = redact_url_credentials(target_url);
    let parsed = Url::parse(target_url)
        .map_err(|e| TabloomError::InvalidUrl(safe_display.clone(), e.to_string()))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(TabloomError::InvalidUrl(
            safe_display,
            "only http and https URLs are supported".to_string(),
        ));
    }
    Ok(())
}

fn format_cdp_proxy_server(raw: &str) -> Result<String> {
    let safe_display = redact_url_credentials(raw);
    let parsed = Url::parse(raw).map_err(|e| {
        TabloomError::InvalidProxy(safe_display.clone(), redact_urls_in_text(&e.to_string()))
    })?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(TabloomError::InvalidProxy(
            safe_display,
            "CDP proxyServer does not support embedded credentials".to_string(),
        ));
    }
    let scheme = if parsed.scheme() == "socks5h" {
        "socks5"
    } else {
        parsed.scheme()
    };
    let host = parsed.host_str().unwrap_or_default();
    match parsed.port() {
        Some(port) => Ok(format!("{scheme}://{host}:{port}")),
        None => Ok(format!("{scheme}://{host}")),
    }
}

fn check_navigate_error(nav_res: &Value) -> Result<()> {
    nav_res
        .get("errorText")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map_or(Ok(()), |err_text| {
            Err(TabloomError::Cdp(redact_urls_in_text(&format!(
                "navigation failed: {err_text}"
            ))))
        })
}

fn check_eval_exception(res: &Value, step: &str) -> Result<()> {
    res.get("exceptionDetails")
        .filter(|e| !e.is_null())
        .map_or(Ok(()), |exc| {
            Err(TabloomError::Cdp(redact_urls_in_text(&format!(
                "{step} evaluation exception: {exc}"
            ))))
        })
}

async fn send_cdp_text(
    ws: &mut WebSocketStream<MaybeTlsStream<TcpStream>>,
    method: &str,
    payload: String,
    deadline: Instant,
) -> Result<()> {
    match timeout_at(deadline, ws.send(Message::Text(payload.into()))).await {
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

    async fn send_cmd_with_timeout(
        &self,
        ws: &mut WebSocketStream<MaybeTlsStream<TcpStream>>,
        method: &str,
        params: Value,
        session_id: Option<&str>,
        cmd_timeout: Duration,
    ) -> Result<Value> {
        let id = self.next_msg_id();
        let mut payload = json!({
            "id": id,
            "method": method,
            "params": params,
        });
        if let Some(sid) = session_id {
            payload["sessionId"] = json!(sid);
        }
        let deadline = Instant::now() + cmd_timeout;
        send_cdp_text(ws, method, payload.to_string(), deadline).await?;

        loop {
            let next_frame = timeout_at(deadline, ws.next())
                .await
                .map_err(|_| TabloomError::Cdp(format!("timeout waiting for {method}")))?;
            match next_frame {
                Some(Ok(Message::Text(txt))) => {
                    let v: Value = serde_json::from_str(&txt)
                        .map_err(|e| TabloomError::Cdp(format!("invalid JSON from CDP: {e}")))?;
                    let id_matches = v.get("id").and_then(Value::as_u64) == Some(id);
                    let resp_sid = v.get("sessionId").and_then(Value::as_str);
                    let sid_matches = resp_sid.is_none() || resp_sid == session_id;
                    if id_matches && sid_matches {
                        if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
                            return Err(TabloomError::Cdp(redact_urls_in_text(&format!(
                                "{method} error: {err}"
                            ))));
                        }
                        return Ok(v.get("result").cloned().unwrap_or(Value::Null));
                    }
                }
                Some(Ok(Message::Ping(p))) => {
                    let _ = timeout_at(deadline, ws.send(Message::Pong(p))).await;
                }
                Some(Err(e)) => {
                    return Err(TabloomError::Cdp(redact_urls_in_text(&format!(
                        "read error on {method}: {e}"
                    ))));
                }
                Some(Ok(Message::Binary(_) | Message::Pong(_) | Message::Frame(_))) => {}
                _ => return Err(TabloomError::Cdp(format!("socket closed during {method}"))),
            }
        }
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
        validate_target_url(target_url)?;
        let cdp_proxy = proxy.map(format_cdp_proxy_server).transpose()?;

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

        let mut ctx_params = json!({ "disposeOnDetach": true });
        if let Some(p) = cdp_proxy {
            ctx_params["proxyServer"] = json!(p);
        }
        let ctx_res = self
            .send_cmd_with_timeout(
                &mut ws,
                "Target.createBrowserContext",
                ctx_params,
                None,
                self.timeout_dur,
            )
            .await?;
        let browser_context_id = ctx_res
            .get("browserContextId")
            .and_then(Value::as_str)
            .ok_or_else(|| TabloomError::Cdp("missing browserContextId".to_string()))?
            .to_string();

        let cycle_result: Result<()> = async {
            let target_res = self
                .send_cmd_with_timeout(
                    &mut ws,
                    "Target.createTarget",
                    json!({ "url": "about:blank", "browserContextId": browser_context_id }),
                    None,
                    self.timeout_dur,
                )
                .await?;
            let target_id = target_res
                .get("targetId")
                .and_then(Value::as_str)
                .ok_or_else(|| TabloomError::Cdp("missing targetId".to_string()))?
                .to_string();

            let attach_res = self
                .send_cmd_with_timeout(
                    &mut ws,
                    "Target.attachToTarget",
                    json!({ "targetId": target_id, "flatten": true }),
                    None,
                    self.timeout_dur,
                )
                .await?;
            let session_id = attach_res
                .get("sessionId")
                .and_then(Value::as_str)
                .ok_or_else(|| TabloomError::Cdp("missing sessionId".to_string()))?
                .to_string();

            let patterns = resource_block.to_cdp_patterns();
            if !patterns.is_empty() {
                self.send_cmd_with_timeout(
                    &mut ws,
                    "Network.enable",
                    json!({}),
                    Some(&session_id),
                    self.timeout_dur,
                )
                .await?;
                self.send_cmd_with_timeout(
                    &mut ws,
                    "Network.setBlockedURLs",
                    json!({ "urls": patterns }),
                    Some(&session_id),
                    self.timeout_dur,
                )
                .await?;
            }

            if let Some(ua) = user_agent {
                self.send_cmd_with_timeout(
                    &mut ws,
                    "Emulation.setUserAgentOverride",
                    json!({ "userAgent": ua }),
                    Some(&session_id),
                    self.timeout_dur,
                )
                .await?;
            }

            let nav_res = self
                .send_cmd_with_timeout(
                    &mut ws,
                    "Page.navigate",
                    json!({ "url": target_url }),
                    Some(&session_id),
                    self.timeout_dur,
                )
                .await?;
            check_navigate_error(&nav_res)?;

            for step in recipe {
                match step {
                    ActionStep::WaitMs { ms } => {
                        tokio::time::sleep(Duration::from_millis(*ms)).await;
                    }
                    ActionStep::ScrollY { pixels } => {
                        let expr = format!("window.scrollBy(0, {pixels})");
                        let res = self
                            .send_cmd_with_timeout(
                                &mut ws,
                                "Runtime.evaluate",
                                json!({ "expression": expr }),
                                Some(&session_id),
                                self.timeout_dur,
                            )
                            .await?;
                        check_eval_exception(&res, "ScrollY")?;
                    }
                    ActionStep::ClickSelector { selector } => {
                        let sel = json!(selector).to_string();
                        let expr = format!("document.querySelector({sel})?.click()");
                        let res = self
                            .send_cmd_with_timeout(
                                &mut ws,
                                "Runtime.evaluate",
                                json!({ "expression": expr }),
                                Some(&session_id),
                                self.timeout_dur,
                            )
                            .await?;
                        check_eval_exception(&res, "ClickSelector")?;
                    }
                    ActionStep::AssertText { text } => {
                        let needle = json!(text).to_string();
                        let expr = format!("(document.body?.innerText || '').includes({needle})");
                        let res = self
                            .send_cmd_with_timeout(
                                &mut ws,
                                "Runtime.evaluate",
                                json!({ "expression": expr, "returnByValue": true }),
                                Some(&session_id),
                                self.timeout_dur,
                            )
                            .await?;
                        check_eval_exception(&res, "AssertText")?;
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

        let cleanup_timeout = self.timeout_dur.min(Duration::from_secs(2));
        let _ = self
            .send_cmd_with_timeout(
                &mut ws,
                "Target.disposeBrowserContext",
                json!({ "browserContextId": browser_context_id }),
                None,
                cleanup_timeout,
            )
            .await;
        let _ = timeout(cleanup_timeout, ws.close(None)).await;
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
        // 0. Invalid target URL & proxyServer validation
        let bad_client = CdpClient::new("ws://127.0.0.1:9222", 500);
        assert!(bad_client
            .run_isolated_tab_cycle(
                "file:///etc/passwd",
                None,
                None,
                &ResourceBlockConfig::default(),
                &[],
            )
            .await
            .is_err());
        assert!(bad_client
            .run_isolated_tab_cycle(
                "not a url",
                None,
                None,
                &ResourceBlockConfig::default(),
                &[],
            )
            .await
            .is_err());
        assert!(bad_client
            .run_isolated_tab_cycle(
                "https://example.com",
                Some("http://user:pass@127.0.0.1:8080"),
                None,
                &ResourceBlockConfig::default(),
                &[],
            )
            .await
            .is_err());
        assert!(format_cdp_proxy_server("http://:pass@127.0.0.1:8080").is_err());
        assert!(format_cdp_proxy_server("not a url").is_err());
        assert_eq!(
            format_cdp_proxy_server("socks5h://127.0.0.1:1080").unwrap(),
            "socks5://127.0.0.1:1080"
        );
        assert_eq!(
            format_cdp_proxy_server("http://proxy.local").unwrap(),
            "http://proxy.local"
        );

        // 1. Clean close frame from server -> triggers `socket closed during ...` immediately
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();
            let _ = ws.next().await;
            let _ = ws.close(None).await;
            // Keep stream open briefly to ensure Close frame triggers immediate error
            tokio::time::sleep(Duration::from_millis(200)).await;
        });

        let client = CdpClient::new(format!("ws://{addr}"), 2_000);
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
            Instant::now() + Duration::from_secs(1),
        )
        .await
        .unwrap_err();
        assert!(send_err
            .to_string()
            .contains("send failed on Page.navigate"));
        server2.await.unwrap();

        // 3. Past deadline on send -> triggers `send timed out on ...`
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
                Instant::now(),
            )
            .await
            {
                assert!(e.to_string().contains("send timed out on Page.navigate"));
                timed_out = true;
                break;
            }
        }
        assert!(timed_out, "expected send_cdp_text timeout");

        let _ = done_tx.send(());
        server3.await.unwrap();
    }
}

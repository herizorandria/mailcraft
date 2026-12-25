// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! HTTP on loopback. Each request is read whole, under a limit and a time, and answered on a
//! thread that may wait for the mail server.

use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, to_bytes};
use axum::extract::{Request as Asked, State};
use axum::http::{HeaderName, HeaderValue, Response as Answer, StatusCode};
use axum::routing::any;

use crate::gateway::{Gateway, MAX_API, MAX_UPLOAD, Request, Response};
use crate::{Listen, ask};

/// How long a request has to arrive, once it has begun.
const ARRIVES: Duration = Duration::from_secs(120);
/// The most requests at work at once. The others wait.
const AT_ONCE: usize = 64;

pub fn serve(listen: Listen, gateway: Gateway) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(AT_ONCE)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let gateway = Arc::new(gateway);
    runtime.block_on(async move {
        let sweep = gateway.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                sweep.sweep();
            }
        });
        let app = axum::Router::new().fallback(any(answer)).with_state(gateway);
        match listen {
            Listen::Port(at) => {
                let listener = tokio::net::TcpListener::bind(at).await.map_err(|e| format!("can't listen on {at}: {e}"))?;
                println!("mailcraft-webmail: listening on {at}");
                axum::serve(listener, app).with_graceful_shutdown(stopped()).await.map_err(|e| e.to_string())
            }
            #[cfg(unix)]
            Listen::Socket(path) => {
                let listener = socket(&path).map_err(|e| format!("can't listen on {}: {e}", path.display()))?;
                println!("mailcraft-webmail: listening on {}", path.display());
                axum::serve(listener, app).with_graceful_shutdown(stopped()).await.map_err(|e| e.to_string())
            }
            #[cfg(not(unix))]
            Listen::Socket(_) => Err("no unix sockets here: give --listen an address".into()),
        }
    })
}

/// A socket at `path`, open to its owner and its group, in place of one an earlier run left.
#[cfg(unix)]
fn socket(path: &std::path::Path) -> std::io::Result<tokio::net::UnixListener> {
    use std::os::unix::fs::{FileTypeExt as _, PermissionsExt as _};
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_socket()) {
        std::fs::remove_file(path)?;
    }
    let listener = tokio::net::UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))?;
    Ok(listener)
}

/// SIGTERM (systemd) or Ctrl+C.
async fn stopped() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut term), Ok(mut int)) = (signal(SignalKind::terminate()), signal(SignalKind::interrupt())) else {
            return std::future::pending().await;
        };
        tokio::select! { _ = term.recv() => {}, _ = int.recv() => {} }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

async fn answer(State(gateway): State<Arc<Gateway>>, asked: Asked) -> Answer<Body> {
    let (head, body) = asked.into_parts();
    let path = head.uri.path().to_string();
    let query = head.uri.query().unwrap_or_default().to_string();
    let most = if path.starts_with("/jmap/upload/") || path == "/m/send" {
        MAX_UPLOAD
    } else if path == "/m/ask/voice" {
        ask::MOST_SOUND
    } else {
        MAX_API
    };
    let body = match tokio::time::timeout(ARRIVES, to_bytes(body, most)).await {
        Ok(Ok(body)) => body.to_vec(),
        Ok(Err(_)) => return into(Response::text(413, "too large")),
        Err(_) => return into(Response::text(408, "too slow")),
    };
    let lines = &head.headers;
    let fields = lines.iter().filter_map(|(k, v)| Some((k.as_str().to_string(), v.to_str().ok()?.to_string()))).collect();
    let request = Request { method: head.method.to_string(), path, query, fields, body };
    into(tokio::task::spawn_blocking(move || gateway.handle(&request)).await.unwrap_or_else(|_| Response::text(500, "something went wrong")))
}

fn into(r: Response) -> Answer<Body> {
    let mut answer = Answer::new(Body::from(r.body));
    *answer.status_mut() = StatusCode::from_u16(r.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    for (name, value) in r.fields {
        if let (Ok(name), Ok(value)) = (HeaderName::from_bytes(name.as_bytes()), HeaderValue::from_str(&value)) {
            answer.headers_mut().append(name, value);
        }
    }
    answer
}

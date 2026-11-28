//! virgo-sync entry point: config from the environment, then serve.
//!
//! `VIRGO_SYNC_DATA_DIR` and `SYNC_TOKEN_PUBKEY` are required — the server
//! refuses to start without a data path or a virgo-auth Ed25519 public key
//! (base64，公钥 = TOKEN_KEY_FILE 的末 32 字节)。共享静态 token 已退役；
//! 客户端凭账号令牌对账，数据按 sub 分库。`VIRGO_SYNC_BIND` defaults to
//! loopback:8090; the k8s Service exposes it.

use std::{path::PathBuf, sync::Arc};

mod otel;

#[tokio::main]
async fn main() {
    let _otel = otel::init("virgo-sync", "todo");
    let data_dir = std::env::var("VIRGO_SYNC_DATA_DIR").expect("VIRGO_SYNC_DATA_DIR 未设置");
    let pubkey = std::env::var("SYNC_TOKEN_PUBKEY").expect("SYNC_TOKEN_PUBKEY 未设置");
    let verifier = Arc::new(
        sync_server::TokenVerifier::from_base64(&pubkey)
            .unwrap_or_else(|error| panic!("SYNC_TOKEN_PUBKEY 无效：{error}")),
    );
    let bind = std::env::var("VIRGO_SYNC_BIND").unwrap_or_else(|_| "127.0.0.1:8090".to_string());

    let state = Arc::new(sync_server::SyncState::new(PathBuf::from(data_dir)));
    let web_dir = std::env::var("VIRGO_SYNC_WEB_DIR").ok().map(PathBuf::from);
    let app = sync_server::build_router(state, verifier, web_dir.as_deref());
    let listener = tokio::net::TcpListener::bind(&bind)
        .await
        .unwrap_or_else(|error| panic!("无法绑定 {bind}：{error}"));
    eprintln!("virgo-sync listening on {bind}");
    tracing::info!("virgo-sync listening");
    axum::serve(listener, app)
        .await
        .expect("server runtime failed");
}

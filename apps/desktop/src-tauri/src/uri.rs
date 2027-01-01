//! Android 的文件选择器交出的是 `content://` URI（SAF 授权），而导入管线按
//! 路径工作。这里把 URI 的字节读出来落到应用缓存，返回一个真实路径；其它平台
//! 原样返回传入的路径。

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct ImportSource {
    /// 导入管线实际打开的真实路径。
    pub path: PathBuf,
    /// 一份副本要被清掉时才记下来（当前总是应用缓存，交给系统回收）。
    pub temporary: bool,
}

/// 一次导入允许的最大字节数：与阅读库的正文规模保持一致，防止把大文件复制
/// 进缓存后才发现无意义。
pub const MAX_IMPORT_BYTES: u64 = 64 * 1024 * 1024;

#[cfg(not(target_os = "android"))]
pub fn materialize(path: &str) -> Result<ImportSource, String> {
    Ok(ImportSource {
        path: PathBuf::from(path),
        temporary: false,
    })
}

#[cfg(target_os = "android")]
pub fn materialize(path: &str) -> Result<ImportSource, String> {
    if !path.starts_with("content://") {
        return Ok(ImportSource {
            path: PathBuf::from(path),
            temporary: false,
        });
    }
    let (name, bytes) = bridge::read(path)?;
    if bytes.len() as u64 > MAX_IMPORT_BYTES {
        return Err(format!(
            "文件太大（{} MB），上限 {} MB",
            bytes.len() / (1024 * 1024),
            MAX_IMPORT_BYTES / (1024 * 1024)
        ));
    }
    let cache = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir())
        .or_else(crate::mobile_data_dir)
        .unwrap_or_else(std::env::temp_dir);
    let file_name = sanitize_name(&name);
    let target = cache.join(format!("import-{}-{file_name}", std::process::id()));
    std::fs::write(&target, &bytes).map_err(|error| format!("写入导入缓存失败：{error}"))?;
    Ok(ImportSource {
        path: target,
        temporary: true,
    })
}

#[cfg(target_os = "android")]
fn sanitize_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    if cleaned.is_empty() || !cleaned.contains('.') {
        "import.html".to_string()
    } else {
        cleaned
    }
}

#[cfg(target_os = "android")]
mod bridge {
    use base64::Engine as _;
    use tauri::plugin::PluginHandle;

    static URI: std::sync::OnceLock<PluginHandle<tauri::Wry>> = std::sync::OnceLock::new();

    pub fn install(handle: PluginHandle<tauri::Wry>) {
        let _ = URI.set(handle);
    }

    pub fn handle() -> Result<&'static PluginHandle<tauri::Wry>, String> {
        URI.get().ok_or_else(|| "SAF 插件未初始化".to_string())
    }

    #[derive(serde::Deserialize)]
    struct Contents {
        data: String,
        #[allow(dead_code)]
        name: String,
    }

    pub fn read(uri: &str) -> Result<(String, Vec<u8>), String> {
        let handle = handle()?;
        let contents: Contents = handle
            .run_mobile_plugin("read", serde_json::json!({ "uri": uri }))
            .map_err(|error| format!("读取所选文件失败：{error}"))?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(contents.data.as_bytes())
            .map_err(|error| format!("所选文件内容损坏：{error}"))?;
        Ok((contents.name, bytes))
    }
}

#[cfg(target_os = "android")]
pub use bridge::install;

#[cfg(target_os = "android")]
pub use bridge::handle;

/// 项目目录选择的返回：`path` 是复制到应用私有目录后的真实路径。
#[cfg(target_os = "android")]
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ImportedProject {
    pub path: String,
    pub name: String,
    pub files: u64,
    pub bytes: u64,
}

/// 导出目标。Kotlin 的原生二选一返回两种形状：
/// `{"kind":"downloads"}` 或 `{"kind":"tree","uri":"…","name":"…"}`。
#[cfg(target_os = "android")]
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ExportTarget {
    Downloads,
    Tree { uri: String, name: String },
}

/// 导出到下载目录/SAF 树后的展示路径与可打开的主文件 URI。
#[cfg(target_os = "android")]
#[derive(Debug, Clone, serde::Deserialize)]
pub struct PublishedExport {
    pub path: String,
    pub dir: String,
    #[serde(default)]
    pub uri: Option<String>,
    #[serde(default)]
    pub files: u64,
    #[serde(default)]
    pub receipt_id: Option<String>,
}

#[cfg(target_os = "android")]
pub async fn pick_project_directory(
    create_todo: bool,
    todo: &str,
) -> Result<Option<ImportedProject>, String> {
    bridge::handle()?
        .run_mobile_plugin_async(
            "pickProjectDirectory",
            serde_json::json!({ "createTodo": create_todo, "todo": todo }),
        )
        .await
        .map_err(|error| format!("选择项目目录失败：{error}"))
}

#[cfg(target_os = "android")]
pub async fn choose_export_target() -> Result<Option<ExportTarget>, String> {
    bridge::handle()?
        .run_mobile_plugin_async("chooseExportTarget", serde_json::json!({}))
        .await
        .map_err(|error| format!("选择保存目标失败：{error}"))
}

#[cfg(target_os = "android")]
pub async fn publish_download(
    source_dir: &str,
    relative_dir: &str,
    article_id: Option<&str>,
) -> Result<PublishedExport, String> {
    bridge::handle()?
        .run_mobile_plugin_async(
            "publishDownload",
            serde_json::json!({ "sourceDir": source_dir, "relativeDir": relative_dir, "articleId": article_id }),
        )
        .await
        .map_err(|error| format!("保存到下载目录失败：{error}"))
}

#[cfg(target_os = "android")]
pub async fn publish_tree(
    tree_uri: &str,
    source_dir: &str,
    article_id: Option<&str>,
) -> Result<PublishedExport, String> {
    bridge::handle()?
        .run_mobile_plugin_async(
            "publishTree",
            serde_json::json!({ "treeUri": tree_uri, "sourceDir": source_dir, "articleId": article_id }),
        )
        .await
        .map_err(|error| format!("保存到所选目录失败：{error}"))
}

#[cfg(target_os = "android")]
pub async fn open_document(uri: &str) -> Result<(), String> {
    bridge::handle()?
        .run_mobile_plugin_async::<serde_json::Value>(
            "openDocument",
            serde_json::json!({ "uri": uri }),
        )
        .await
        .map(|_| ())
        .map_err(|error| format!("打开文件失败：{error}"))
}

#[cfg(target_os = "android")]
pub async fn copy_saved_location(path: &str, uri: &str) -> Result<(), String> {
    bridge::handle()?
        .run_mobile_plugin_async::<serde_json::Value>(
            "copySavedLocation",
            serde_json::json!({"path":path,"uri":uri}),
        )
        .await
        .map(|_| ())
        .map_err(|e| format!("复制保存位置失败：{e}"))
}

#[cfg(target_os = "android")]
pub async fn share_saved_article(article_id: &str, receipt_id: &str) -> Result<(), String> {
    bridge::handle()?
        .run_mobile_plugin_async::<serde_json::Value>(
            "shareSavedArticle",
            serde_json::json!({"articleId":article_id,"receiptId":receipt_id}),
        )
        .await
        .map(|_| ())
        .map_err(|e| format!("分享文章包失败：{e}"))
}

/// Synchronous native connection snapshot. Call from a blocking worker only.
#[cfg(target_os = "android")]
pub fn network_online() -> bool {
    #[derive(serde::Deserialize)]
    struct NetworkStatus {
        online: bool,
    }
    bridge::handle()
        .and_then(|h| {
            h.run_mobile_plugin::<NetworkStatus>("networkOnline", serde_json::json!({}))
                .map_err(|e| e.to_string())
        })
        .is_ok_and(|s| s.online)
}

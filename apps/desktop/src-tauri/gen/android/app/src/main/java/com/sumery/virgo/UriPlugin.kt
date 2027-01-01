package com.sumery.virgo

import android.annotation.SuppressLint
import android.app.Activity
import android.app.AlertDialog
import android.content.ContentValues
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Build
import android.os.Environment
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.util.Base64
import android.webkit.MimeTypeMap
import androidx.activity.result.ActivityResult
import androidx.core.content.FileProvider
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.io.FileOutputStream
import java.util.UUID

@InvokeArg
class ReadUriArgs {
  var uri: String = ""
}

@InvokeArg
class PickProjectArgs {
  var createTodo: Boolean = false
  var todo: String = ""
}

@InvokeArg
class PublishDownloadArgs {
  var sourceDir: String = ""
  var relativeDir: String = "Virgo"
  var articleId: String? = null
}

@InvokeArg
class PublishTreeArgs {
  var treeUri: String = ""
  var sourceDir: String = ""
  var articleId: String? = null
}

@InvokeArg
class ShareSavedArticleArgs {
  var articleId: String = ""
  var receiptId: String = ""
}

@InvokeArg
class CopySavedLocationArgs {
  var path: String = ""
  var uri: String = ""
}

@InvokeArg
class OpenDocumentArgs {
  var uri: String = ""
}

/**
 * SAF（Storage Access Framework）桥。
 *
 * Android 的目录不是普通路径：`ACTION_OPEN_DOCUMENT_TREE` 交回的是
 * `content://…` 树 URI，Rust 侧没有 ContentResolver，不能当项目根。项目选择
 * 因此走「选目录 → 复制到应用私有目录 → 交给 Rust 按真实路径打开」；导出则
 * 走 MediaStore（下载目录）或 SAF 树（用户选的其他目录），不需要
 * MANAGE_EXTERNAL_STORAGE，也不要求应用上架 Play。
 *
 * 文件导入（`read`）仍保留在同一个插件里：`content://` 文件读成字节交给
 * Rust 落缓存，见 `apps/desktop/src-tauri/src/uri.rs`。
 */
class UriPlugin(private val host: Activity) : Plugin(host) {
  companion object {
    private const val MAX_FILES = 4_000L
    private const val MAX_BYTES = 200L * 1024 * 1024
    private const val MAX_DEPTH = 24
    private const val READ_WRITE =
      Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
    private val SKIP_DIRS = setOf(
      ".git", "node_modules", "target", "build", "dist", ".gradle", ".venv", "venv",
      "pods", ".idea", ".next", ".cache", ".svn", ".hg",
    )
  }

  private data class CopyStats(var files: Long = 0, var bytes: Long = 0)

  private data class CreatedFile(val uri: Uri, val name: String)

  // ---------------------------------------------------------------------------
  // 文件导入（既有能力）

  // INTERNET describes a network that can route internet traffic. Do not
  // require VALIDATED: a user-configured LAN proxy can work without Google's probe.
  @Command
  fun networkOnline(invoke: Invoke) {
    val manager = host.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
    val capabilities = manager.activeNetwork?.let(manager::getNetworkCapabilities)
    val online = capabilities?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true
    invoke.resolve(JSObject().apply { put("online", online) })
  }

  @Command
  fun read(invoke: Invoke) {
    val args = invoke.parseArgs(ReadUriArgs::class.java)
    try {
      val uri = Uri.parse(args.uri)
      val name = displayName(uri)
      val bytes = host.contentResolver.openInputStream(uri)?.use { it.readBytes() }
        ?: throw java.io.IOException("无法打开所选文件")
      val out = JSObject()
      out.put("data", Base64.encodeToString(bytes, Base64.NO_WRAP))
      out.put("name", name)
      invoke.resolve(out)
    } catch (error: Exception) {
      invoke.reject(error.message ?: "读取所选文件失败")
    }
  }

  private fun displayName(uri: Uri): String {
    host.contentResolver
      .query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
      ?.use { cursor ->
        if (cursor.moveToFirst()) return cursor.getString(0) ?: ""
      }
    return ""
  }

  // ---------------------------------------------------------------------------
  // 项目目录：选 SAF 目录，复制到应用私有目录，返回真实路径

  @Command
  fun pickProjectDirectory(invoke: Invoke) {
    try {
      startActivityForResult(invoke, directoryIntent(), "projectDirectoryResult")
    } catch (error: Exception) {
      invoke.reject(error.message ?: "无法打开目录选择器")
    }
  }

  @ActivityCallback
  fun projectDirectoryResult(invoke: Invoke, result: ActivityResult) {
    if (result.resultCode != Activity.RESULT_OK || result.data?.data == null) {
      // 取消不是错误：Rust 侧按 null 处理，界面保持原状。
      invoke.resolve()
      return
    }
    val treeUri = result.data!!.data!!
    try {
      val args = invoke.parseArgs(PickProjectArgs::class.java)
      persistGrant(treeUri)
      Thread {
        var destination: File? = null
        try {
          val rootId = DocumentsContract.getTreeDocumentId(treeUri)
          if (args.createTodo) createTodoDocument(treeUri, rootId, args.todo)
          val name = documentName(treeUri, rootId).ifBlank { "project" }
          destination = createProjectDir(name)
          val stats = CopyStats()
          copyTree(treeUri, rootId, destination, 0, stats)
          val out = JSObject()
          out.put("path", destination.absolutePath)
          out.put("name", name)
          out.put("files", stats.files)
          out.put("bytes", stats.bytes)
          invoke.resolve(out)
        } catch (error: Exception) {
          destination?.deleteRecursively()
          invoke.reject(error.message ?: "导入项目目录失败", error)
        }
      }.start()
    } catch (error: Exception) {
      invoke.reject(error.message ?: "导入项目目录失败", error)
    }
  }

  /** 以所选目录名建副本目录；同名已存在时加序号，避免覆盖上一次导入。 */
  private fun createProjectDir(name: String): File {
    val base = safeName(name)
    var candidate = File(host.filesDir, "projects/$base")
    var index = 2
    while (candidate.exists()) {
      candidate = File(host.filesDir, "projects/$base-$index")
      index += 1
    }
    if (!candidate.mkdirs() && !candidate.isDirectory) {
      throw java.io.IOException("无法创建项目副本目录")
    }
    return candidate
  }

  @SuppressLint("NewApi")
  private fun directoryIntent(): Intent {
    val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
      addFlags(READ_WRITE or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
    }
    // 起点尽量落在 Download，方便用户先看到手机里已有的项目；Android 11+
    // 系统会拒绝把 Download 根当作授权目标，但允许继续点进子目录。
    if (Build.VERSION.SDK_INT >= 26) {
      try {
        intent.putExtra(
          DocumentsContract.EXTRA_INITIAL_URI,
          Uri.parse("content://com.android.externalstorage.documents/document/primary%3ADownload"),
        )
      } catch (_: Exception) {
        // 提供方不认这个起点就退回默认位置。
      }
    }
    return intent
  }

  private fun copyTree(treeUri: Uri, parentId: String, destination: File, depth: Int, stats: CopyStats) {
    if (depth > MAX_DEPTH) throw IllegalStateException("目录层级超过 $MAX_DEPTH 层，已停止导入")
    val resolver = host.contentResolver
    val children = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentId)
    resolver.query(
      children,
      arrayOf(
        DocumentsContract.Document.COLUMN_DOCUMENT_ID,
        DocumentsContract.Document.COLUMN_DISPLAY_NAME,
        DocumentsContract.Document.COLUMN_MIME_TYPE,
      ),
      null,
      null,
      null,
    )?.use { cursor ->
      while (cursor.moveToNext()) {
        val id = cursor.getString(0) ?: continue
        val name = cursor.getString(1) ?: continue
        val mime = cursor.getString(2) ?: ""
        if (mime == DocumentsContract.Document.MIME_TYPE_DIR) {
          if (name.lowercase() in SKIP_DIRS) continue
          val child = File(destination, safeName(name))
          if (!child.mkdirs() && !child.isDirectory) {
            throw java.io.IOException("无法创建副本目录：${child.name}")
          }
          copyTree(treeUri, id, child, depth + 1, stats)
        } else {
          val documentUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, id)
          val target = File(destination, safeName(name))
          target.parentFile?.mkdirs()
          resolver.openInputStream(documentUri)?.use { input ->
            FileOutputStream(target).use { output ->
              val buffer = ByteArray(8 * 1024)
              while (true) {
                val read = input.read(buffer)
                if (read < 0) break
                stats.bytes += read
                if (stats.bytes > MAX_BYTES) {
                  throw IllegalStateException("所选目录超过 200 MB，已停止导入")
                }
                output.write(buffer, 0, read)
              }
            }
          } ?: throw java.io.IOException("无法读取：$name")
          stats.files += 1
          if (stats.files > MAX_FILES) {
            throw IllegalStateException("所选目录超过 4,000 个文件，已停止导入")
          }
        }
      }
    } ?: throw java.io.IOException("无法读取所选目录")
  }

  private fun createTodoDocument(treeUri: Uri, rootId: String, content: String) {
    val resolver = host.contentResolver
    if (findChild(treeUri, rootId, "TODO.md") != null) {
      throw IllegalStateException("该目录已有 TODO.md：请直接选择这个项目，不要重复创建")
    }
    val parent = DocumentsContract.buildDocumentUriUsingTree(treeUri, rootId)
    val document = DocumentsContract.createDocument(resolver, parent, "text/markdown", "TODO.md")
      ?: DocumentsContract.createDocument(resolver, parent, "text/plain", "TODO.md")
      ?: throw IllegalStateException("所选目录不允许写入 TODO.md")
    resolver.openOutputStream(document)?.use { it.write(content.toByteArray(Charsets.UTF_8)) }
      ?: throw java.io.IOException("无法写入 TODO.md")
  }

  // ---------------------------------------------------------------------------
  // 导出目标：下载目录（默认）或 SAF 目录

  @Command
  fun chooseExportTarget(invoke: Invoke) {
    host.runOnUiThread {
      try {
        val dialog = AlertDialog.Builder(host)
          .setTitle("保存到")
          .setItems(arrayOf("下载目录（推荐）", "选择其他目录…")) { _, which ->
            if (which == 0) {
              invoke.resolve(JSObject().apply { put("kind", "downloads") })
            } else {
              try {
                startActivityForResult(invoke, directoryIntent(), "exportTreeResult")
              } catch (error: Exception) {
                invoke.reject(error.message ?: "无法打开目录选择器")
              }
            }
          }
          .setNegativeButton("取消") { _, _ -> invoke.resolve() }
          .setOnCancelListener { invoke.resolve() }
          .create()
        dialog.show()
      } catch (error: Exception) {
        invoke.reject(error.message ?: "无法显示保存目标")
      }
    }
  }

  @ActivityCallback
  fun exportTreeResult(invoke: Invoke, result: ActivityResult) {
    if (result.resultCode != Activity.RESULT_OK || result.data?.data == null) {
      invoke.resolve()
      return
    }
    val treeUri = result.data!!.data!!
    try {
      persistGrant(treeUri)
      val rootId = DocumentsContract.getTreeDocumentId(treeUri)
      val out = JSObject()
      out.put("kind", "tree")
      out.put("uri", treeUri.toString())
      out.put("name", documentName(treeUri, rootId))
      invoke.resolve(out)
    } catch (error: Exception) {
      invoke.reject(error.message ?: "无法读取所选目录", error)
    }
  }

  @Command
  fun publishDownload(invoke: Invoke) {
    val args = invoke.parseArgs(PublishDownloadArgs::class.java)
    Thread {
      try {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
          throw IllegalStateException("Android 10 以下不能直接写下载目录，请选择「其他目录」")
        }
        val source = File(args.sourceDir)
        if (!source.isDirectory) throw java.io.IOException("导出暂存目录不存在")
        val published = args.articleId?.let { publishHtmlBundle(source, it, null) } ?: publishToDownloads(source, args.relativeDir)
        invoke.resolve(published)
      } catch (error: Exception) {
        invoke.reject(error.message ?: "保存到下载目录失败", error)
      }
    }.start()
  }

  @SuppressLint("NewApi")
  private fun publishToDownloads(source: File, relativeDir: String): JSObject {
    val files = source.listFiles()?.flatMap { collectFiles(it) } ?: emptyList()
    if (files.isEmpty()) throw java.io.IOException("没有可保存的文件")
    val rootPath = Environment.DIRECTORY_DOWNLOADS + "/" + sanitizeRelative(relativeDir)
    val displayRoot = "$rootPath/${source.name}"
    val usedNames = mutableMapOf<String, MutableSet<String>>()
    val main = files.firstOrNull { it.parentFile == source && it.extension.lowercase() in setOf("html", "md") }
      ?: files.first()
    var mainUri: Uri? = null
    var mainRelative: String? = null
    for (file in files) {
      val relative = file.relativeTo(source).invariantSeparatorsPath
      val parent = relative.substringBeforeLast('/', "")
      val directory = if (parent.isEmpty()) displayRoot else "$displayRoot/$parent"
      val name = uniqueDownloadName(directory, safeName(file.name), usedNames)
      val uri = insertDownload(directory, name, mimeOf(file), file)
      if (file == main) {
        mainUri = uri
        mainRelative = if (parent.isEmpty()) name else "$parent/$name"
      }
    }
    val out = JSObject()
    out.put("path", "$displayRoot/${mainRelative ?: main.name}")
    out.put("dir", displayRoot)
    mainUri?.let { out.put("uri", it.toString()) }
    out.put("files", files.size)
    return out
  }

  @SuppressLint("NewApi")
  private fun insertDownload(
    directory: String,
    displayName: String,
    mime: String,
    source: File,
  ): Uri {
    val resolver = host.contentResolver
    val values = ContentValues().apply {
      put(MediaStore.MediaColumns.DISPLAY_NAME, displayName)
      put(MediaStore.MediaColumns.MIME_TYPE, mime)
      put(MediaStore.MediaColumns.RELATIVE_PATH, directory)
      put(MediaStore.MediaColumns.IS_PENDING, 1)
    }
    val collection = MediaStore.Downloads.EXTERNAL_CONTENT_URI
    val uri = resolver.insert(collection, values)
      ?: throw java.io.IOException("无法在下载目录创建 $displayName")
    try {
      resolver.openOutputStream(uri)?.use { output ->
        source.inputStream().use { input -> input.copyTo(output) }
      } ?: throw java.io.IOException("无法写入下载目录：$displayName")
      val done = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
      resolver.update(uri, done, null, null)
    } catch (error: Exception) {
      resolver.delete(uri, null, null)
      throw error
    }
    return uri
  }

  private fun uniqueDownloadName(
    directory: String,
    name: String,
    used: MutableMap<String, MutableSet<String>>,
  ): String {
    val existing = downloadNames(directory)
    val reserved = used.getOrPut(directory) { mutableSetOf() }
    val taken = existing + reserved
    val base = name.substringBeforeLast('.', name)
    val extension = if (name.contains('.')) "." + name.substringAfterLast('.') else ""
    var candidate = name
    var index = 2
    while (candidate.lowercase() in taken) {
      candidate = "$base-$index$extension"
      index += 1
    }
    reserved += candidate
    return candidate
  }

  @SuppressLint("NewApi")
  private fun downloadNames(directory: String): Set<String> {
    val projection = arrayOf(MediaStore.MediaColumns.DISPLAY_NAME)
    val selection =
      "${MediaStore.MediaColumns.RELATIVE_PATH} = ? OR ${MediaStore.MediaColumns.RELATIVE_PATH} = ?"
    val args = arrayOf(directory, "$directory/")
    val names = mutableSetOf<String>()
    host.contentResolver
      .query(MediaStore.Downloads.EXTERNAL_CONTENT_URI, projection, selection, args, null)
      ?.use { cursor ->
        while (cursor.moveToNext()) {
          cursor.getString(0)?.lowercase()?.let { names += it }
        }
      }
    return names
  }

  private fun collectFiles(file: File): List<File> =
    if (file.isDirectory) file.listFiles()?.flatMap { collectFiles(it) } ?: emptyList() else listOf(file)

  @Command
  fun publishTree(invoke: Invoke) {
    val args = invoke.parseArgs(PublishTreeArgs::class.java)
    Thread {
      try {
        val treeUri = Uri.parse(args.treeUri)
        val source = File(args.sourceDir)
        if (!source.isDirectory) throw java.io.IOException("导出暂存目录不存在")
        val published = args.articleId?.let { publishHtmlBundle(source, it, treeUri) } ?: publishToTree(treeUri, source)
        invoke.resolve(published)
      } catch (error: Exception) {
        invoke.reject(error.message ?: "保存到所选目录失败", error)
      }
    }.start()
  }

  private fun publishToTree(treeUri: Uri, source: File): JSObject {
    val resolver = host.contentResolver
    val rootId = DocumentsContract.getTreeDocumentId(treeUri)
    val rootName = documentName(treeUri, rootId)
    val wrapperId = ensureDirectory(treeUri, rootId, source.name)
    val usedNames = mutableMapOf<String, MutableSet<String>>()
    val files = source.listFiles()?.flatMap { collectFiles(it) } ?: emptyList()
    if (files.isEmpty()) throw java.io.IOException("没有可保存的文件")
    val main = files.firstOrNull { it.parentFile == source && it.extension.lowercase() in setOf("html", "md") }
      ?: files.first()
    var mainUri: Uri? = null
    var mainRelative: String? = null
    fun walk(directory: File, parentId: String, relativePrefix: String) {
      for (child in directory.listFiles().orEmpty().sortedBy { it.name }) {
        if (child.isDirectory) {
          if (child.name.lowercase() in SKIP_DIRS) continue
          val id = ensureDirectory(treeUri, parentId, child.name)
          val childPrefix = if (relativePrefix.isEmpty()) child.name else "$relativePrefix/${child.name}"
          walk(child, id, childPrefix)
        } else {
          val created = createTreeFile(treeUri, parentId, child, usedNames)
          if (child == main) {
            mainUri = created.uri
            mainRelative = if (relativePrefix.isEmpty()) {
              created.name
            } else {
              "$relativePrefix/${created.name}"
            }
          }
        }
      }
    }
    walk(source, wrapperId, "")
    val displayDir = "$rootName/${source.name}"
    val out = JSObject()
    out.put("path", "$displayDir/${mainRelative ?: main.name}")
    out.put("dir", displayDir)
    mainUri?.let { out.put("uri", it.toString()) }
    out.put("files", files.size)
    return out
  }

  private fun ensureDirectory(treeUri: Uri, parentId: String, name: String): String {
    val existing = findChild(treeUri, parentId, safeName(name), directory = true)
    if (existing != null) return existing
    val resolver = host.contentResolver
    val parent = DocumentsContract.buildDocumentUriUsingTree(treeUri, parentId)
    val created = DocumentsContract.createDocument(
      resolver, parent, DocumentsContract.Document.MIME_TYPE_DIR, safeName(name),
    ) ?: throw java.io.IOException("无法在所选目录创建文件夹：$name")
    return DocumentsContract.getDocumentId(created)
  }

  private fun createTreeFile(
    treeUri: Uri,
    parentId: String,
    source: File,
    used: MutableMap<String, MutableSet<String>>,
  ): CreatedFile {
    val resolver = host.contentResolver
    val name = uniqueTreeName(treeUri, parentId, safeName(source.name), used)
    val parent = DocumentsContract.buildDocumentUriUsingTree(treeUri, parentId)
    val created = DocumentsContract.createDocument(
      resolver, parent, mimeOf(source), name,
    ) ?: throw java.io.IOException("无法在所选目录创建文件：$name")
    resolver.openOutputStream(created)?.use { output ->
      source.inputStream().use { input -> input.copyTo(output) }
    } ?: throw java.io.IOException("无法写入所选目录：$name")
    return CreatedFile(created, name)
  }

  private fun uniqueTreeName(
    treeUri: Uri,
    parentId: String,
    name: String,
    used: MutableMap<String, MutableSet<String>>,
  ): String {
    val existing = childNames(treeUri, parentId)
    val reserved = used.getOrPut(parentId) { mutableSetOf() }
    val taken = existing + reserved
    val base = name.substringBeforeLast('.', name)
    val extension = if (name.contains('.')) "." + name.substringAfterLast('.') else ""
    var candidate = name
    var index = 2
    while (candidate.lowercase() in taken) {
      candidate = "$base-$index$extension"
      index += 1
    }
    reserved += candidate
    return candidate
  }

  private fun childNames(treeUri: Uri, parentId: String): Set<String> {
    val resolver = host.contentResolver
    val children = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentId)
    val names = mutableSetOf<String>()
    resolver.query(
      children,
      arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME),
      null,
      null,
      null,
    )?.use { cursor ->
      while (cursor.moveToNext()) {
        cursor.getString(0)?.lowercase()?.let { names += it }
      }
    }
    return names
  }

  private fun findChild(
    treeUri: Uri,
    parentId: String,
    name: String,
    directory: Boolean? = null,
  ): String? {
    val resolver = host.contentResolver
    val children = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentId)
    resolver.query(
      children,
      arrayOf(
        DocumentsContract.Document.COLUMN_DOCUMENT_ID,
        DocumentsContract.Document.COLUMN_DISPLAY_NAME,
        DocumentsContract.Document.COLUMN_MIME_TYPE,
      ),
      null,
      null,
      null,
    )?.use { cursor ->
      while (cursor.moveToNext()) {
        val id = cursor.getString(0) ?: continue
        val childName = cursor.getString(1) ?: continue
        if (!childName.equals(name, ignoreCase = true)) continue
        val isDirectory = cursor.getString(2) == DocumentsContract.Document.MIME_TYPE_DIR
        if (directory != null && directory != isDirectory) continue
        return id
      }
    }
    return null
  }

  // HTML is a bundle: preserve relative image names and persist an exact native manifest.
  // The existing Markdown publisher keeps its behaviour. No public-directory enumeration for ZIP.
  private fun publishHtmlBundle(source: File, articleId: String, treeUri: Uri?): JSObject {
    val stageRoot = File(host.filesDir, "exports-staging").canonicalFile
    val canonical = source.canonicalFile
    require(canonical.path.startsWith(stageRoot.path + File.separator)) { "导出暂存目录无效" }
    val children = source.listFiles() ?: throw java.io.IOException("没有可保存的文件")
    val html = children.singleOrNull { it.isFile && it.extension.equals("html", true) }
      ?: throw java.io.IOException("没有唯一 HTML 主文件")
    val imageDir = children.singleOrNull { it.name == "img" && it.isDirectory }
    require(children.all { it == html || it == imageDir }) { "文章包中存在未知文件" }
    val files = listOf(html) + imageDir?.listFiles().orEmpty().sortedBy { it.name }
    require(files.size <= ArticleBundleArchive.MAX_FILES && files.sumOf { it.length() } in 1..ArticleBundleArchive.MAX_BYTES) { "文章包超过文件数量或 200 MB 上限" }
    val expected = files.mapIndexed { index, file ->
      val expectedParent = if (index == 0) canonical else File(canonical, "img")
      require(file.isFile && file.canonicalFile.parentFile == expectedParent && file.canonicalFile.name == file.name) { "文章包文件路径无效" }
      require(file.name == safeName(file.name)) { "文章包文件名需要重新保存" }
      val name = file.relativeTo(source).invariantSeparatorsPath
      val (bytes, sha) = ArticleBundleArchive.digest(file.inputStream())
      SavedArticleEntry(name, "content://pending/$index", bytes, sha)
    }
    ArticleBundleArchive.validate(expected)
    val suffix = UUID.randomUUID().toString().take(8)
    val wrapperName = "${safeName(source.name).take(140)}-$suffix"
    val resolver = host.contentResolver
    val receipts = ArticleExportReceipts(host)
    val createdUris = mutableListOf<Uri>()
    val entries = mutableListOf<SavedArticleEntry>()
    var displayDir = "${Environment.DIRECTORY_DOWNLOADS}/Virgo/$wrapperName"
    var parent: Uri? = null
    var imageParent: Uri? = null
    try {
      if (treeUri != null) {
        require(treeUri.scheme == "content") { "所选保存目录已失效" }
        val rootId = DocumentsContract.getTreeDocumentId(treeUri)
        val wrapper = DocumentsContract.createDocument(resolver, DocumentsContract.buildDocumentUriUsingTree(treeUri, rootId), DocumentsContract.Document.MIME_TYPE_DIR, wrapperName)
          ?: throw java.io.IOException("无法创建文章包目录")
        parent = wrapper
        val actualName = documentName(treeUri, DocumentsContract.getDocumentId(wrapper))
        require(actualName.isNotBlank() && actualName == safeName(actualName)) { "所选目录名无效" }
        displayDir = "${documentName(treeUri, rootId)}/$actualName"
        if (files.size > 1) {
          imageParent = DocumentsContract.createDocument(resolver, wrapper, DocumentsContract.Document.MIME_TYPE_DIR, "img")
            ?: throw java.io.IOException("无法创建图片目录")
          require(documentName(treeUri, DocumentsContract.getDocumentId(imageParent!!)) == "img") { "图片目录名称已变化，请重新保存" }
        }
      }
      files.forEachIndexed { index, file ->
        val item = expected[index]
        val uri = if (treeUri == null) {
          val folder = if (index == 0) displayDir else "$displayDir/img"
          insertDownload(folder, file.name, mimeOf(file), file)
        } else {
          val target = if (index == 0) parent!! else imageParent!!
          val created = DocumentsContract.createDocument(resolver, target, mimeOf(file), file.name)
            ?: throw java.io.IOException("无法写入所选目录")
          createdUris.add(created)
          resolver.openOutputStream(created)?.use { output -> file.inputStream().use { input -> input.copyTo(output) } }
            ?: throw java.io.IOException("无法写入所选目录")
          created
        }
        if (treeUri == null) createdUris.add(uri)
        require(displayName(uri) == file.name) { "保存文件名称已变化，请重新保存" }
        if (treeUri == null) {
          val expectedFolder = if (index == 0) displayDir else "$displayDir/img"
          val actualFolder = resolver.query(uri, arrayOf(MediaStore.MediaColumns.RELATIVE_PATH), null, null, null)?.use { cursor ->
            if (cursor.moveToFirst()) cursor.getString(0)?.trimEnd('/') else null
          }
          require(actualFolder == expectedFolder) { "保存位置已变化，请重新保存" }
        }
        entries.add(item.copy(uri = uri.toString()))
      }
      val main = entries.first()
      val path = "$displayDir/${main.name}"
      val receipt = receipts.save(articleId, path, entries)
      return JSObject().apply { put("path", path); put("dir", displayDir); put("uri", main.uri); put("files", entries.size); put("receipt_id", receipt) }
    } catch (error: Exception) {
      // Only the newly created exact documents are ours; do not delete directories or other files.
      createdUris.asReversed().forEach { uri ->
        runCatching { if (treeUri == null) resolver.delete(uri, null, null) else DocumentsContract.deleteDocument(resolver, uri) }
      }
      throw error
    }
  }

  // Copy a saved relative display location plus the existing content URI, never an invented absolute path.
  @Command
  fun copySavedLocation(invoke: Invoke) {
    val args = invoke.parseArgs(CopySavedLocationArgs::class.java)
    host.runOnUiThread {
      try {
        require(args.path.isNotBlank() && args.path.length <= 4096 && !args.path.startsWith('/') && args.path.none { it.isISOControl() }) { "保存位置记录无效" }
        val uri = Uri.parse(args.uri)
        require(uri.scheme == "content" && !uri.authority.isNullOrBlank() && args.uri.length <= 4096) { "保存位置记录无效" }
        val clipboard = host.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        clipboard.setPrimaryClip(ClipData.newPlainText("Virgo 保存位置", "${args.path}\n${args.uri}"))
        invoke.resolve()
      } catch (error: Exception) { invoke.reject(error.message ?: "无法复制保存位置") }
    }
  }

  private val shareLock = Any()
  private val archiveDir get() = File(host.cacheDir, "article-archives")
  // Only our generated cache names are aged out; app startup also prunes stale archives.
  init { runCatching { pruneShareArchives(archiveDir) } }
  private fun pruneShareArchives(dir: File) {
    val now = System.currentTimeMillis()
    // Do not remove a recently shared URI while the receiving application may still be reading.
    dir.listFiles().orEmpty().filter { it.isFile && it.name.matches(Regex("virgo-article-[A-Za-z0-9-]+\\.zip")) && now - it.lastModified() > 24L * 60 * 60 * 1000 }.forEach { it.delete() }
  }
  private fun cleanShareArchives(): File {
    val dir = archiveDir
    if (!dir.isDirectory && !dir.mkdirs()) throw java.io.IOException("无法创建文章包缓存")
    pruneShareArchives(dir)
    require(dir.listFiles().orEmpty().count { it.isFile && it.name.startsWith("virgo-article-") } < 8) { "文章包缓存已满，请稍后重试" }
    return dir
  }

  @Command
  fun shareSavedArticle(invoke: Invoke) {
    val args = invoke.parseArgs(ShareSavedArticleArgs::class.java)
    Thread {
      var archive: File? = null
      try {
        val receipts = ArticleExportReceipts(host)
        val receipt = receipts.load(args.articleId, args.receiptId)
        val output = synchronized(shareLock) {
          val dir = cleanShareArchives()
          val file = File.createTempFile("virgo-article-", ".zip", dir)
          archive = file
          ArticleBundleArchive.writeFile(receipt.entries, file) { entry ->
            // Exact receipt-owned URI only. Missing, moved, modified or revoked files fail closed.
            try {
              require(displayName(Uri.parse(entry.uri)) == entry.name.substringAfterLast('/'))
              receipts.read(entry) ?: throw java.io.IOException("文件不可读取")
            } catch (error: Exception) {
              // Document providers may emit absolute paths and lengthy platform internals.
              // Preserve the actionable failure, not their raw path/exception text in the UI.
              throw java.io.IOException("保存文件已移动、删除或无访问权限，请重新保存 HTML", error)
            }
          }
          file
        }
        val archiveName = safeName(receipt.entries.first { !it.name.contains('/') }.name.substringBeforeLast('.')).take(150) + ".zip"
        val uri = FileProvider.getUriForFile(host, "${host.packageName}.fileprovider", output, archiveName)
        host.runOnUiThread {
          try {
            val intent = Intent(Intent.ACTION_SEND).apply {
              type = "application/zip"
              putExtra(Intent.EXTRA_STREAM, uri)
              clipData = ClipData.newUri(host.contentResolver, "Virgo 完整文章包", uri)
              addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            host.startActivity(Intent.createChooser(intent, "分享完整文章包").apply { addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION) })
            invoke.resolve()
          } catch (error: Exception) { output.delete(); invoke.reject("无法打开系统分享，请重试") }
        }
      } catch (error: Exception) { archive?.delete(); invoke.reject(error.message ?: "无法生成完整文章包，请重新保存 HTML") }
    }.start()
  }

  // ---------------------------------------------------------------------------
  // 已导出的文件用系统查看器打开

  @Command
  fun openDocument(invoke: Invoke) {
    val args = invoke.parseArgs(OpenDocumentArgs::class.java)
    try {
      val uri = Uri.parse(args.uri)
      val intent = Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(uri, host.contentResolver.getType(uri) ?: "*/*")
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
      }
      host.startActivity(intent)
      invoke.resolve()
    } catch (error: Exception) {
      invoke.reject(error.message ?: "没有可以打开这个文件的应用")
    }
  }

  // ---------------------------------------------------------------------------
  // 工具

  private fun persistGrant(treeUri: Uri) {
    try {
      host.contentResolver.takePersistableUriPermission(treeUri, READ_WRITE)
    } catch (_: SecurityException) {
      // 有些提供方只给只读授权；本次复制/写入仍可能成功，失败时再报。
    }
  }

  private fun documentName(treeUri: Uri, documentId: String): String {
    val resolver = host.contentResolver
    val document = DocumentsContract.buildDocumentUriUsingTree(treeUri, documentId)
    resolver.query(
      document,
      arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME),
      null,
      null,
      null,
    )?.use { cursor ->
      if (cursor.moveToFirst()) return cursor.getString(0) ?: ""
    }
    return "所选目录"
  }

  private fun safeName(name: String): String {
    val cleaned = name
      .replace(Regex("[\\\\/:*?\"<>|]"), "_")
      .replace(Regex("\\p{Cntrl}"), "")
      .trim()
      .trimEnd('.')
    return when {
      cleaned.isEmpty() || cleaned == "." || cleaned == ".." -> "file"
      cleaned.length > 160 -> cleaned.take(160)
      else -> cleaned
    }
  }

  private fun sanitizeRelative(value: String): String {
    val parts = value.split('/').filter { it.isNotBlank() && it != "." && it != ".." }
    return parts.joinToString("/").ifEmpty { "Virgo" }
  }

  private fun mimeOf(file: File): String {
    val extension = file.extension.lowercase()
    return when (extension) {
      "md" -> "text/markdown"
      "html", "htm" -> "text/html"
      "txt" -> "text/plain"
      else -> MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension)
        ?: "application/octet-stream"
    }
  }
}

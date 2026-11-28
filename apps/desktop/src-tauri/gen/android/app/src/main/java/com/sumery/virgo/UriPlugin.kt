package com.sumery.virgo

import android.annotation.SuppressLint
import android.app.Activity
import android.app.AlertDialog
import android.content.ContentValues
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.util.Base64
import android.webkit.MimeTypeMap
import androidx.activity.result.ActivityResult
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.io.FileOutputStream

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
}

@InvokeArg
class PublishTreeArgs {
  var treeUri: String = ""
  var sourceDir: String = ""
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
        val published = publishToDownloads(source, args.relativeDir)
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
        val published = publishToTree(treeUri, source)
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

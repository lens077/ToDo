package com.sumery.virgo

import android.content.Context
import android.net.Uri
import android.util.AtomicFile
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.util.UUID

/** Native-only save receipt. A renderer can select a receipt but cannot submit file URIs to archive. */
internal class ArticleExportReceipts(private val context: Context) {
  data class Receipt(val id: String, val articleId: String, val path: String, val entries: List<SavedArticleEntry>)
  private val root get() = File(context.filesDir, "article-export-receipts")
  private fun recordFile(articleId: String): File {
    require(articleId.isNotBlank() && articleId.length <= 200 && articleId.none { it.isISOControl() }) { "文章编号无效" }
    val hash = ArticleBundleArchive.digest(articleId.byteInputStream()).second
    return File(root, "$hash.json")
  }
  fun save(articleId: String, path: String, entries: List<SavedArticleEntry>): String {
    ArticleBundleArchive.validate(entries)
    val id = UUID.randomUUID().toString()
    val record = JSONObject().put("id", id).put("articleId", articleId).put("path", path).put("entries", JSONArray().apply {
      entries.forEach { put(JSONObject().put("name", it.name).put("uri", it.uri).put("bytes", it.bytes).put("sha256", it.sha256)) }
    })
    val file = recordFile(articleId)
    if (!root.isDirectory && !root.mkdirs()) throw IOException("无法保存文章包清单")
    val atomic = AtomicFile(file)
    val out = atomic.startWrite()
    try { out.write(record.toString().toByteArray(Charsets.UTF_8)); atomic.finishWrite(out) }
    catch (error: Exception) { atomic.failWrite(out); throw error }
    return id
  }
  fun load(articleId: String, id: String): Receipt {
    require(id.length == 36) { "没有完整文章包记录，请重新保存 HTML" }
    val file = AtomicFile(recordFile(articleId))
    val json = try { JSONObject(String(file.readFully(), Charsets.UTF_8)) }
      catch (_: Exception) { throw IOException("完整文章包记录已失效，请重新保存 HTML") }
    require(json.getString("id") == id && json.getString("articleId") == articleId) { "文章包记录已更新，请重新保存 HTML" }
    val array = json.getJSONArray("entries")
    require(array.length() <= ArticleBundleArchive.MAX_FILES) { "文章包文件数量无效" }
    val entries = (0 until array.length()).map { i -> array.getJSONObject(i).let { j ->
      SavedArticleEntry(j.getString("name"), j.getString("uri"), j.getLong("bytes"), j.getString("sha256"))
    } }
    ArticleBundleArchive.validate(entries)
    return Receipt(id, articleId, json.getString("path"), entries)
  }
  fun read(entry: SavedArticleEntry): java.io.InputStream? {
    val uri = Uri.parse(entry.uri)
    require(uri.scheme == "content" && !uri.authority.isNullOrBlank()) { "文章包地址已失效" }
    return context.contentResolver.openInputStream(uri)
  }
}

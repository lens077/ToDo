package com.sumery.virgo

import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest
import java.util.Locale
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/** Only a publisher-owned manifest can supply these entries; no filesystem enumeration at share time. */
internal data class SavedArticleEntry(val name: String, val uri: String, val bytes: Long, val sha256: String)
internal object ArticleBundleArchive {
  const val MAX_BYTES = 200L * 1024 * 1024
  const val MAX_FILES = 4000
  private val imageName = Regex("[A-Za-z0-9._-]{1,200}")
  private val hash = Regex("[a-f0-9]{64}")
  fun digest(input: InputStream): Pair<Long, String> = input.use { stream ->
    val md = MessageDigest.getInstance("SHA-256")
    val buf = ByteArray(64 * 1024)
    var total = 0L
    while (true) {
      val count = stream.read(buf)
      if (count < 0) break
      if (count == 0) continue
      total += count
      require(total <= MAX_BYTES) { "文章包超过 200 MB" }
      md.update(buf, 0, count)
    }
    total to md.digest().joinToString("") { "%02x".format(it) }
  }
  fun validate(entries: List<SavedArticleEntry>) {
    require(entries.isNotEmpty() && entries.size <= MAX_FILES) { "文章包文件数量无效或超过 4000" }
    require(entries.count { !it.name.contains('/') && it.name.lowercase(Locale.ROOT).endsWith(".html") } == 1) { "文章包缺少唯一 HTML 主文件" }
    val seen = mutableSetOf<String>()
    val uris = mutableSetOf<String>()
    var total = 0L
    for (entry in entries) {
      val parts = entry.name.split('/')
      require(parts.all { it.isNotBlank() && it != "." && it != ".." && it.length <= 240 && it.none { ch -> ch == '\\' || ch == ':' || ch.isISOControl() } }) { "文章包文件名不安全" }
      require(parts.size == 1 && parts[0].lowercase(Locale.ROOT).endsWith(".html") || parts.size == 2 && parts[0] == "img" && imageName.matches(parts[1])) { "文章包含非正文/图片条目" }
      require(seen.add(entry.name.lowercase(Locale.ROOT))) { "文章包文件名重复" }
      require(entry.uri.startsWith("content://") && entry.uri.length <= 4096 && uris.add(entry.uri)) { "文章包文件地址无效或重复" }
      require(entry.bytes in 1..MAX_BYTES && hash.matches(entry.sha256)) { "文章包文件大小或校验信息无效" }
      total += entry.bytes
      require(total <= MAX_BYTES) { "文章包超过 200 MB" }
    }
  }
  fun write(entries: List<SavedArticleEntry>, output: OutputStream, read: (SavedArticleEntry) -> InputStream?) {
    validate(entries)
    ZipOutputStream(output).use { zip ->
      for (entry in entries) {
        val md = MessageDigest.getInstance("SHA-256")
        val buf = ByteArray(64 * 1024)
        var count = 0L
        zip.putNextEntry(ZipEntry(entry.name))
        (read(entry) ?: throw IOException("保存文件不存在，请重新保存文章")).use { stream ->
          while (true) {
            val n = stream.read(buf)
            if (n < 0) break
            if (n == 0) continue
            count += n
            if (count > entry.bytes) throw IOException("已保存文件发生变化，请重新保存文章")
            md.update(buf, 0, n)
            zip.write(buf, 0, n)
          }
        }
        if (count != entry.bytes || md.digest().joinToString("") { "%02x".format(it) } != entry.sha256) {
          throw IOException("已保存文件发生变化，请重新保存文章")
        }
        zip.closeEntry()
      }
    }
  }
  fun writeFile(entries: List<SavedArticleEntry>, output: File, read: (SavedArticleEntry) -> InputStream?) {
    try { output.outputStream().use { write(entries, it, read) } }
    catch (error: Exception) { output.delete(); throw error }
  }
}

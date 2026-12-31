package com.sumery.virgo

import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.zip.ZipInputStream

class ArticleBundleArchiveTest {
  private val html = "<html><body><img src=\"img/1.png\"><img src=\"img/2.png\"></body></html>".toByteArray()
  private val png1 = java.util.Base64.getDecoder().decode("iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAIAAACQkWg2AAAAF0lEQVR4nGP4z8BAEiJN9aiGUQ1DSgMAkPn/Afnh+ngAAAAASUVORK5CYII=")
  private val png2 = java.util.Base64.getDecoder().decode("iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAIAAACQkWg2AAAAFUlEQVR4nGNgCPhPGhrVMKph+GoAABoQTxCui9dqAAAAAElFTkSuQmCC")
  private val inputs = mapOf("文章.html" to html, "img/1.png" to png1, "img/2.png" to png2)
  private fun entry(name: String, data: ByteArray, id: Int): SavedArticleEntry {
    val (size, hash) = ArticleBundleArchive.digest(data.inputStream())
    return SavedArticleEntry(name, "content://synthetic/$id", size, hash)
  }
  private val entries = inputs.entries.mapIndexed { i, (name, data) -> entry(name, data, i) }
  @Test fun exactBundleAndOfflineRelativeReferences() {
    val output = ByteArrayOutputStream()
    ArticleBundleArchive.write(entries, output) { inputs[it.name]?.inputStream() }
    val decoded = mutableMapOf<String, ByteArray>()
    ZipInputStream(output.toByteArray().inputStream()).use { zip ->
      while (true) { val e = zip.nextEntry ?: break; decoded[e.name] = zip.readBytes() }
    }
    assertEquals(inputs.keys, decoded.keys)
    for ((name, bytes) in inputs) assertArrayEquals(bytes, decoded.getValue(name))
    val refs = Regex("src=\"([^\"]+)\"").findAll(decoded.getValue("文章.html").decodeToString()).map { it.groupValues[1] }.toList()
    assertTrue(refs.all { it in decoded })
  }
  @Test fun rejectsTraversalAndAliases() {
    for (name in listOf("../stolen.html", "/abs.html", "img/../secret.png", "img\\other.png", "img/evil:foo.png", "img/nested/x.png", "other.png")) {
      assertThrows(IllegalArgumentException::class.java) { ArticleBundleArchive.validate(entries + entries[1].copy(name=name,uri="content://new/1")) }
    }
    assertThrows(IllegalArgumentException::class.java) { ArticleBundleArchive.validate(entries + entries[1].copy(name="img/1.PNG",uri="content://new/2")) }
    assertThrows(IllegalArgumentException::class.java) { ArticleBundleArchive.validate(entries + entries[1].copy(name="img/new.png")) }
    assertThrows(IllegalArgumentException::class.java) { ArticleBundleArchive.validate(entries + entries[1].copy(name="img/foreign.png",uri="file:///secret")) }
  }
  @Test fun missingAlteredOrOversizedFilesRejectedAndPartialZipRemoved() {
    val dir = java.nio.file.Files.createTempDirectory("virgo-bundle-test-").toFile()
    try {
      val path = File(dir, "article.zip")
      assertThrows(Exception::class.java) { ArticleBundleArchive.writeFile(entries, path) { if(it.name == "img/1.png") null else inputs[it.name]?.inputStream() } }
      assertFalse(path.exists())
      assertThrows(Exception::class.java) { ArticleBundleArchive.writeFile(entries, path) { if(it.name == "img/1.png") ByteArray(png1.size) { 9 }.inputStream() else inputs[it.name]?.inputStream() } }
      assertFalse(path.exists())
      assertThrows(Exception::class.java) { ArticleBundleArchive.writeFile(entries, path) { if(it.name == "img/1.png") ByteArray(png1.size + 1).inputStream() else inputs[it.name]?.inputStream() } }
      assertFalse(path.exists())
      assertThrows(IllegalArgumentException::class.java) { ArticleBundleArchive.validate(entries.mapIndexed { i,e -> if(i==1)e.copy(bytes=ArticleBundleArchive.MAX_BYTES) else e }) }
    } finally { dir.deleteRecursively() }
  }
  @Test fun exactlyOneHtmlAndNoDuplicateCaseInsensitive() {
    assertThrows(IllegalArgumentException::class.java) { ArticleBundleArchive.validate(entries.drop(1)) }
    assertThrows(IllegalArgumentException::class.java) { ArticleBundleArchive.validate(entries + entry("b.html",html,4)) }
    assertThrows(IllegalArgumentException::class.java) { ArticleBundleArchive.validate(entries + entries[1].copy(name="img/1.PNG",uri="content://new/3")) }
  }
}

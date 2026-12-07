package io.github.zidan44.mailcraft

import android.content.Context
import android.system.Os
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.util.concurrent.Executors
import java.util.zip.ZipInputStream

/** Prepares app-private data and read-only code from the installed APK. PostgreSQL runs in the MCP child. */
class PhoneAgentStore(private val context: Context) {
    private val libraries get() = File(context.applicationInfo.nativeLibraryDir)
    private val helper get() = File(libraries, "libmailcraft_agent_store.so")
    private val root = File(context.noBackupFilesDir, "agent-store-pg17")
    private val work = Executors.newSingleThreadExecutor()
    val available get() = helper.canExecute()

    fun configure(on: Boolean, done: (Result<Unit>) -> Unit) {
        work.execute {
            done(runCatching {
                if (on) {
                    check(available)
                    check(root.isDirectory || root.mkdir())
                    val runtime = File(root, "runtime")
                    publish("runtime.zip", runtime)
                    // Android assigns a new native library directory after package replacement.
                    // Atomic links let a restarting helper refresh its code without modifying the database.
                    link(runtime, "bin/postgres", helper)
                    link(runtime, "lib/postgresql/vector.so", File(libraries, "libpgvector.so"))
                    link(runtime, "lib/postgresql/plpgsql.so", File(libraries, "libplpgsql.so"))
                    val cluster = File(root, "cluster")
                    publish("cluster.zip", cluster)
                    val version = File(cluster, "PG_VERSION")
                    check(version.length() in 2..4 && version.readText().trim() == "17")
                    val resources = File(cluster, "mailcraft-runtime").toPath()
                    val expected = java.nio.file.Paths.get("../runtime")
                    if (!Files.isSymbolicLink(resources)) Files.createSymbolicLink(resources, expected)
                    check(Files.readSymbolicLink(resources) == expected)
                }
                Unit
            })
        }
    }

    private fun publish(asset: String, directory: File) {
        if (directory.exists()) { check(directory.isDirectory); return }
        val staging = Files.createTempDirectory(root.toPath(), ".initializing-").toFile()
        try {
            Os.chmod(staging.path, 448) // PostgreSQL requires an owner-private data directory.
            ZipInputStream(context.assets.open("agent-store/$asset")).use { zip ->
                var bytes = 0L
                var entries = 0
                val parent = staging.canonicalFile.toPath()
                while (true) {
                    val entry = zip.nextEntry ?: break
                    check(++entries <= 8192)
                    val dest = File(staging, entry.name).canonicalFile
                    check(dest.toPath().startsWith(parent) && dest.toPath() != parent)
                    if (entry.isDirectory) { check(dest.isDirectory || dest.mkdirs()); continue }
                    dest.parentFile?.let { check(it.isDirectory || it.mkdirs()) }
                    dest.outputStream().use { out ->
                        val buffer = ByteArray(32 * 1024)
                        while (true) {
                            val count = zip.read(buffer)
                            if (count < 0) break
                            bytes += count
                            check(bytes <= 256L * 1024 * 1024)
                            out.write(buffer, 0, count)
                        }
                        out.fd.sync()
                    }
                }
            }
            Files.move(staging.toPath(), directory.toPath(), StandardCopyOption.ATOMIC_MOVE)
        } finally {
            if (staging.exists()) staging.deleteRecursively()
        }
    }

    private fun link(runtime: File, name: String, target: File) {
        check(target.isFile)
        val link = File(runtime, name).toPath()
        Files.createDirectories(link.parent)
        if (Files.isSymbolicLink(link) && Files.readSymbolicLink(link) == target.toPath()) return
        val temporary = Files.createTempDirectory(link.parent, ".link-")
        try {
            val next = Files.createSymbolicLink(temporary.resolve("next"), target.toPath())
            Files.move(next, link, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
        } finally {
            temporary.toFile().deleteRecursively()
        }
    }
}

package ok

import java.io.File
import java.io.FileInputStream
import java.io.InputStream
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlin.random.Random
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** Bad.kt 와 비슷하지만 괜찮은 코드 */
class Ok(private val names: Map<String, String>, private val scope: CoroutineScope) {
    private val lock = ReentrantLock()
    private val apiToken = System.getenv("API_TOKEN") ?: ""
    private var count = 0

    @Volatile
    private var cached: Ok? = null

    fun name(key: String): Int {
        return names[key]?.length ?: 0
    }

    fun first(all: List<String>): String {
        return all.find { it.isEmpty() } ?: error("없음")
    }

    fun shared(): Ok {
        if (cached == null) {
            synchronized(this) {
                if (cached == null) {
                    cached = Ok(names, scope)
                }
            }
        }
        return cached ?: this
    }

    fun readOne(path: String): Int {
        val input = FileInputStream(path)
        return input.use { it.read() }
    }

    fun readAll(path: String): Int {
        return FileInputStream(path).use { it.read() }
    }

    fun lend(path: String): InputStream {
        val input = FileInputStream(path)
        return input
    }

    fun bump() {
        lock.withLock { count += 1 }
        lock.lock()
        try {
            count += 1
        } finally {
            lock.unlock()
        }
    }

    fun swallow(path: String) {
        try {
            readOne(path)
        } catch (e: Exception) {
            // 없으면 처음 실행하는 것이다.
        }
    }

    fun refresh() {
        scope.launch { bump() }
    }

    fun prune(all: MutableList<String>) {
        all.removeAll { it.isEmpty() }
        for (s in all.toList()) {
            if (s.isBlank()) {
                all.remove(s)
            }
        }
    }

    fun sum(xs: IntArray): Int {
        var total = 0
        for (i in xs.indices) {
            total += xs[i]
        }
        for (i in 0 until xs.size) {
            total += xs[i]
        }
        for (i in 0..<xs.size) {
            total += xs[i]
        }
        return total
    }

    fun area(w: Int, h: Int): Long {
        return w.toLong() * h
    }

    fun clean(name: String, old: File): String {
        if (!old.delete()) {
            println("못 지움")
        }
        return name.trim()
    }

    fun join(all: List<String>): String = buildString {
        for (s in all) {
            append(s)
        }
    }

    fun collect(all: List<String>): List<String> {
        val out = mutableListOf<String>()
        for (s in all) {
            out += s
        }
        return out
    }

    fun etag(body: ByteArray): ByteArray {
        return MessageDigest.getInstance("MD5").digest(body)
    }

    fun makeToken(): ByteArray {
        val token = ByteArray(16)
        SecureRandom().nextBytes(token)
        return token
    }

    fun dice(): Int = Random.nextInt(6) + 1

    fun close(x: Double): Boolean {
        return kotlin.math.abs(x - 0.1) < 1e-9 || x == 0.5
    }
}

data class Point(val x: Int)

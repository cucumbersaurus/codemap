package bad

import java.io.File
import java.io.FileInputStream
import java.security.MessageDigest
import java.util.concurrent.locks.ReentrantLock
import kotlin.random.Random
import kotlinx.coroutines.* // 기대: WildImport

/** 죽거나, 섞이거나, 뚫리는 코틀린 코드 */
class Bad(private val names: Map<String, String>) {
    private val lock = ReentrantLock()
    private val apiToken = "q8Zt3vLx0PfRw7KdYb2N" // 기대: HardSecret
    private var count = 0
    private var cached: Bad? = null

    fun name(key: String): Int {
        return names[key]!!.length // 기대: NullDeref
    }

    fun first(all: List<String>): String {
        return all.find { it.isEmpty() }!! // 기대: NullDeref
    }

    fun shared(): Bad {
        if (cached == null) { // 기대: ThreadShared
            synchronized(this) {
                if (cached == null) {
                    cached = Bad(names)
                }
            }
        }
        return cached ?: this
    }

    fun readOne(path: String): Int {
        val input = FileInputStream(path) // 기대: LeakPath
        return input.read()
    }

    fun bump() {
        lock.lock() // 기대: LeakPath
        count += compute()
        lock.unlock()
    }

    private fun compute(): Int = count * 2

    fun swallow(path: String) {
        try {
            readOne(path)
        } catch (e: Exception) { // 기대: Swallowed
        }
    }

    fun refresh() {
        GlobalScope.launch { // 기대: LeakPath
            bump()
        }
    }

    fun prune(all: MutableList<String>) {
        for (s in all) {
            if (s.isEmpty()) {
                all.remove(s) // 기대: LoopMutation
            }
        }
    }

    fun sum(xs: IntArray): Int {
        var total = 0
        for (i in 0..xs.size) {
            total += xs[i] // 기대: Bounds
        }
        return total
    }

    fun area(w: Int, h: Int): Long {
        return (w * h).toLong() // 기대: SizeMath
    }

    fun clean(name: String, old: File): String {
        name.trim() // 기대: IgnoredResult
        old.delete() // 기대: IgnoredResult
        return name
    }

    fun join(all: List<String>): String {
        var out = ""
        for (s in all) {
            out += s // 기대: Quadratic
        }
        return out
    }

    fun collect(all: List<String>): List<String> {
        var out = listOf<String>()
        for (s in all) {
            out += s // 기대: Quadratic
        }
        return out
    }

    fun digits(all: List<String>): Int {
        var n = 0
        for (s in all) {
            if (Regex("[0-9]+").matches(s)) { // 기대: LoopWaste
                n++
            }
        }
        return n
    }

    fun hashPassword(password: String): ByteArray {
        val md = MessageDigest.getInstance("SHA-1") // 기대: WeakSecurity
        return md.digest(password.toByteArray())
    }

    fun makeToken(): String {
        val token = Random.nextLong().toString(16) // 기대: WeakSecurity
        return token
    }

    fun close(x: Double): Boolean {
        return x == 0.1 // 기대: OddCondition
    }
}

class Point(val x: Int) {
    override fun equals(other: Any?): Boolean { // 기대: OddCondition
        return other is Point && other.x == x
    }
}

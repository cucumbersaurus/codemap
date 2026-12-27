package ok

import java.io.File
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.locks.ReentrantLock
import javax.sql.DataSource
import kotlin.concurrent.thread
import kotlin.concurrent.withLock

class Options(val marks: MutableSet<Char> = mutableSetOf(','))

data class Item(val id: String, val tags: MutableList<String>)

val shared = Options()

class OkStore(private val dir: File, private val dataSource: DataSource) {
    private val lock = ReentrantLock()
    private val sent = AtomicInteger()

    fun options(): Options {
        val o = Options(shared.marks.toMutableSet())
        o.marks.add('|')
        return o
    }

    fun tag(item: Item, tag: String): Item {
        val next = item.copy(tags = item.tags.toMutableList())
        next.tags.add(tag)
        return next
    }

    fun head(file: File): String = file.bufferedReader().use { it.readLine() ?: "" }

    fun alive(): Boolean = dataSource.connection.use { it.isValid(1) }

    fun send(item: Item) {
        thread {
            println(item.id)
            sent.incrementAndGet()
        }.join()
    }

    fun reload(): Int {
        val lines = File(dir, "index").readLines()
        return lock.withLock { lines.size }
    }

    fun unique(items: List<Item>): List<String> {
        val seen = mutableSetOf<String>()
        for (item in items) {
            if (!seen.contains(item.id)) {
                seen.add(item.id)
            }
        }
        return seen.toList()
    }

    fun rises(xs: List<Int>): Int {
        var n = 0
        for (i in 0 until xs.size - 1) {
            if (xs[i + 1] > xs[i]) n++
        }
        return n
    }
}

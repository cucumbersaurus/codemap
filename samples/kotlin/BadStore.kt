package bad

import java.io.File
import java.util.concurrent.locks.ReentrantLock
import javax.sql.DataSource
import kotlin.concurrent.thread
import kotlin.concurrent.withLock

class Options(val marks: MutableSet<Char> = mutableSetOf(','))

data class Item(val id: String, val tags: MutableList<String>)

val shared = Options()

class BadStore(private val dir: File, private val dataSource: DataSource) {
    private val lock = ReentrantLock()
    private var sent = 0

    fun options(): Options {
        val o = shared
        o.marks.add('|') // 기대: SharedDefault
        return o
    }

    fun tag(item: Item, tag: String): Item {
        val next = item.copy()
        next.tags.add(tag) // 기대: SharedDefault
        return next
    }

    fun head(file: File): String {
        val r = file.bufferedReader() // 기대: LeakPath
        val s = r.readLine() ?: return ""
        r.close()
        return s
    }

    fun alive(): Boolean {
        val c = dataSource.connection // 기대: LeakPath
        val ok = c.isValid(1)
        c.close()
        return ok
    }

    fun sendAll(items: List<Item>) {
        items.map { thread { sent++ } }.forEach { it.join() } // 기대: ThreadShared, HotCost
    }

    fun reload(): Int {
        lock.withLock {
            return File(dir, "index").readLines().size // 기대: LockHeld
        }
    }

    fun unique(items: List<Item>): List<String> {
        val seen = mutableListOf<String>()
        for (item in items) {
            if (!seen.contains(item.id)) { // 기대: Quadratic
                seen.add(item.id)
            }
        }
        return seen
    }

    fun rises(xs: List<Int>): Int {
        var n = 0
        for (i in xs.indices) {
            if (xs[i + 1] > xs[i]) n++ // 기대: Bounds
        }
        return n
    }
}

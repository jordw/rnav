package demo

class Box<T>(val item: T) {
    fun unwrap(): T = item
}

fun <T : Comparable<T>> peak(a: T, b: T): T = if (a > b) a else b

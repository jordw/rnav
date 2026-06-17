package demo

class Counter {
    private val v: Int = 0
    fun value(): Int = v

    // Operator function for + with Int.
    operator fun plus(n: Int): Int = v + n

    // Internal helper, callable from any file in this module.
    internal fun helper(): Int = v + 1

    // Private helper, only visible inside this class.
    private fun secret(): Int = v - 1

    fun useSecret(): Int = secret()
}

// Extension function on String.
fun String.shout(): String = uppercase()

// Generic function on Comparable.
fun <T : Comparable<T>> peak(a: T, b: T): T = if (a > b) a else b

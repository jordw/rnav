package demo

inline fun twice(x: Int, block: (Int) -> Int): Int = block(block(x))

fun bump(x: Int): Int = twice(x) { it + 1 }

package demo

const val limit: Int = 10

fun bound(x: Int): Int = if (x > limit) limit else x

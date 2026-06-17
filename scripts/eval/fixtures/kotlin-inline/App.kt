package demo

fun run(): Int = twice(1) { it * 2 } + bump(10)

fun main() { println(run()) }

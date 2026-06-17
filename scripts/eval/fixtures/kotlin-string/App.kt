package demo

// String literal mentioning the symbol must NOT be rewritten by rename.
val tag: String = "process"

fun run(): Int = process(5) + tag.length

fun main() { println(run()) }

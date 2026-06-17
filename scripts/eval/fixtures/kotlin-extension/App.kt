package demo

fun run(): Int {
    val a = "hi".shout()
    val b = "world".shout()
    return a.length + b.length
}

fun main() { println(run()) }

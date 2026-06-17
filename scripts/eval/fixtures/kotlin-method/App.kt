package demo

fun run(): Int {
    val c = Counter()
    val byPlus = c + 3
    val msg = "hi".shout()
    val top = peak(1, 2)
    return c.value() + c.helper() + c.useSecret() + byPlus + msg.length + top
}

fun main() { println(run()) }

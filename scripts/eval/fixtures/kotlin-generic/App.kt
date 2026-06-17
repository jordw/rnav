package demo

fun run(): Int {
    val box = Box(7)
    val top = peak(2, 5)
    return box.unwrap() + top
}

fun main() { println(run()) }

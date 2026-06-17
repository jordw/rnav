package demo

fun run(): Int {
    val p = Point(3, 4)
    return p.px + p.py + p.magnitudeSq()
}

fun main() { println(run()) }

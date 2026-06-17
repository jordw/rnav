package demo

fun run(): Int {
    return Aye().compute(1) + Bee().compute(2)
}

fun main() { println(run()) }

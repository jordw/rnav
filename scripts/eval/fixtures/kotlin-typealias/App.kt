package demo

fun run(): Int {
    val t: Tally = emptyTally()
    return t.size
}

fun main() { println(run()) }

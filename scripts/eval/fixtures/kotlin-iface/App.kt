package demo

fun run(): Int {
    val a: Greeter = Hi()
    val b: Greeter = Loud()
    return a.greet().length + b.greet().length
}

fun main() { println(run()) }

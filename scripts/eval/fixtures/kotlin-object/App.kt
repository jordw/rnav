package demo

fun run(): Int = Registry.compute(5) + Registry.bump(2)

fun main() { println(run()) }

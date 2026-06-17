package demo

fun run(): Int = Outer.Inner().value()

fun main() { println(run()) }

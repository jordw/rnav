package demo

interface Greeter {
    fun greet(): String = "hello"
}

class Hi : Greeter {
    override fun greet(): String = "hi"
}

class Loud : Greeter {
    override fun greet(): String = "HEY"
}

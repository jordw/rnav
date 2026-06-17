package demo

fun apply(op: Op, x: Int): Int = when (op) {
    is Op.Add -> x + 1
    is Op.Sub -> x - op.n
    is Op.Mul -> x * 2
}

fun run(): Int {
    return apply(Op.Add, 1) + apply(Op.Sub(2), 5) + apply(Op.Mul, 3)
}

fun main() { println(run()) }

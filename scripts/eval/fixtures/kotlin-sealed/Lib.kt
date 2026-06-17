package demo

sealed class Op {
    object Add : Op()
    class Sub(val n: Int) : Op()
    object Mul : Op()
}

package demo

object Registry {
    fun compute(x: Int): Int = x * 2
    fun bump(x: Int): Int = compute(x) + 1
}

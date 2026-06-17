package demo

// `compute` here is a parameter name that shadows the top-level fn within
// this function body. The body should not reference the top-level fn,
// so renaming the top-level fn must NOT touch the param name.
fun shadowed(compute: Int): Int = compute + 1

fun run(): Int {
    return compute(5) + shadowed(2)
}

fun main() { println(run()) }

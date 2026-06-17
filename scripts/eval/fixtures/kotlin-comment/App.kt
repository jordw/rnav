package demo

// Note: this app calls compute from Lib and not anywhere else.
// The word compute appearing in comments must not be rewritten by rename.
/* Block comment also mentions compute. */
fun run(): Int = compute(5)

fun main() { println(run()) }

package demo

data class Point(val px: Int, val py: Int) {
    fun magnitudeSq(): Int = px * px + py * py
}

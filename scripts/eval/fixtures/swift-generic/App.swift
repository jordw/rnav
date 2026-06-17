public func run() -> Int {
    let n = identity(42)
    let p = Pair(first: 1, second: 2)
    let q = p.swap()
    return n + q.first + q.second
}

public func run() -> Int {
    return helper(1) + useLocal() + useParam(helper: 5)
}

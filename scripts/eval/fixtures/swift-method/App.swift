public func run() -> Int {
    var c = Counter.make()
    c.bump()
    return c.value() + c.doubled
}

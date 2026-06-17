public func fetch() async -> Int {
    return 7
}

public func produce() async -> Int {
    let v = await fetch()
    return v + 1
}

public func helper(_ x: Int) -> Int {
    return x + 1
}

public func useLocal() -> Int {
    let helper = 100
    return helper
}

public func useParam(helper: Int) -> Int {
    return helper * 2
}

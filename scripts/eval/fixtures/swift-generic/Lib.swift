public func identity<T>(_ x: T) -> T {
    return x
}

public struct Pair<T> {
    public var first: T
    public var second: T

    public func swap() -> Pair<T> {
        return Pair(first: second, second: first)
    }
}

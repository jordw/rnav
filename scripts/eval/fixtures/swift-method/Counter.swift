public struct Counter {
    var v: Int = 0
    public static var defaultStep: Int = 1

    public func value() -> Int {
        return v
    }

    public var doubled: Int {
        return v * 2
    }

    public static func make() -> Counter {
        return Counter(v: 0)
    }

    public mutating func bump() {
        v += Counter.defaultStep
    }
}

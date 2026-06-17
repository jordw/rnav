public struct Box {
    public var width: Double
    public var height: Double
}

extension Box {
    public func area() -> Double {
        return width * height
    }
}

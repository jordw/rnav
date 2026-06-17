public protocol Container {
    associatedtype Item
    func fetch() -> Item
}

public struct IntBox: Container {
    public func fetch() -> Int { return 42 }
}

public struct Bag {
    var items: [Int] = [10, 20, 30]

    public subscript(i: Int) -> Int {
        return items[i]
    }

    public func first() -> Int {
        return items[0]
    }
}

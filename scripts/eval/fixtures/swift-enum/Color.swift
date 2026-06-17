public enum Color {
    case red
    case green
    case blue
}

public func describe(_ c: Color) -> String {
    switch c {
    case .red: return "R"
    case .green: return "G"
    case .blue: return "B"
    }
}

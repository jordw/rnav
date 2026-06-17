namespace Demo;

public static class Lib {
    public static T Identity<T>(T x) => x;
}

public class Box<T> {
    public T Held = default!;
    public T Get() => Held;
}

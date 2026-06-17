namespace Demo;

public static class App {
    public static int Run() {
        var inner = new Outer.Inner();
        return inner.Compute(5);
    }
    public static void Main() => System.Console.WriteLine(Run());
}

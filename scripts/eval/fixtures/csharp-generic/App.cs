namespace Demo;

public static class App {
    public static int Run() {
        int a = Lib.Identity<int>(7);
        var b = new Box<int> { Held = 3 };
        return a + b.Get();
    }
    public static void Main() => System.Console.WriteLine(Run());
}

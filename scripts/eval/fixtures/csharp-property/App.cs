namespace Demo;

public static class App {
    public static int Run() {
        var b = new Box();
        b.Value = 5;
        int x = b.Value;
        return x + b.Value;
    }
    public static void Main() => System.Console.WriteLine(Run());
}

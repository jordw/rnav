namespace Demo;

public static class App {
    public static int Run() {
        var p = new Point(1, 2);
        return p.X + p.Y;
    }
    public static void Main() => System.Console.WriteLine(Run());
}

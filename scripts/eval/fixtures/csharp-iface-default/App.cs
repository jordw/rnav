namespace Demo;

public static class App {
    public static string Run() {
        IGreeter g = new Hi();
        return g.Greet();
    }
    public static void Main() => System.Console.WriteLine(Run());
}

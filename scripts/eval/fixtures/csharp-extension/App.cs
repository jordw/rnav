namespace Demo;

public static class App {
    public static string Run() {
        return "hi".Shout();
    }
    public static void Main() => System.Console.WriteLine(Run());
}

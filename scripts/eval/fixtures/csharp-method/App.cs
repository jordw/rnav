namespace Demo;

public static class App {
    public static int Run() {
        var c = Counter.Make();
        c.Tally = 7;
        return c.Value() + c.Tally;
    }
    public static void Main() => System.Console.WriteLine(Run());
}

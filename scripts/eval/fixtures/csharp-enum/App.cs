namespace Demo;

public static class App {
    public static int Run() {
        Color c = Color.Green;
        if (c == Color.Green) return 1;
        return 0;
    }
    public static void Main() => System.Console.WriteLine(Run());
}

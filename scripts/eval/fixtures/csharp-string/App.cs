namespace Demo;

public static class App {
    public static int Run() {
        string label = "Compute";
        System.Console.WriteLine(label);
        return Lib.Compute(5);
    }
    public static void Main() => System.Console.WriteLine(Run());
}

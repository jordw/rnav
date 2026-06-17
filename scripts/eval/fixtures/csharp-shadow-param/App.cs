namespace Demo;

public static class App {
    public static int Wrap(int Compute) {
        return Compute + 1;
    }
    public static int Run() {
        return Lib.Compute(5) + Wrap(3);
    }
    public static void Main() => System.Console.WriteLine(Run());
}

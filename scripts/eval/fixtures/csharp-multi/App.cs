namespace Demo;

public static class App {
    public static int Run() => A.RunA() + B.RunB() + C.RunC() + Lib.Compute(6);
    public static void Main() => System.Console.WriteLine(Run());
}

namespace Demo;
using System;

public static class App {
    public static int Run() {
        Func<int, int> f = Lib.Compute;
        return f(5) + Lib.Compute(2);
    }
    public static void Main() => System.Console.WriteLine(Run());
}

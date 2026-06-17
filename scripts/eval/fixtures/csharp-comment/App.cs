namespace Demo;

// Note: also see Compute usage below.
public static class App {
    /// <summary>Wraps Compute for callers.</summary>
    public static int Run() => Lib.Compute(5);
    public static void Main() => System.Console.WriteLine(Run());
}

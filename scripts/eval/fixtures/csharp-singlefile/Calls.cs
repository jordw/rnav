namespace Demo;

public static class Calls {
    public static int A() => Helper.Compute(1) + Helper.Compute(2);
    public static int B() => Helper.Compute(3) + Helper.Compute(4);
    public static int C() => Helper.Compute(5) + Helper.Compute(6);
    public static int Run() => A() + B() + C() + Helper.Compute(7);
    public static void Main() => System.Console.WriteLine(Run());
}

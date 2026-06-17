namespace Demo;

public static class App {
    public static int Run() {
        var s = new Service();
        return s.Compute(3) + s.Hello(2);
    }
    public static void Main() => System.Console.WriteLine(Run());
}

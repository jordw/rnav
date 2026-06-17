namespace Demo;
using System.Threading.Tasks;

public static class App {
    public static async Task<int> Run() => await Lib.Fetch();
    public static void Main() => System.Console.WriteLine(Run().Result);
}

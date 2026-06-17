namespace Demo;
using System.Threading.Tasks;

public static class Lib {
    public static async Task<int> Fetch() {
        await Task.Yield();
        return 42;
    }
}

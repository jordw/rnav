package com.example.shp;

public class Lib {
    public static int compute(int x) {
        return x + 100;
    }

    // parameter `compute` shadows the static method name.
    public static int useParam(int compute) {
        return compute + 1;
    }
}

package com.example.en;

public class Inline {
    public static int run() {
        return Color.RED.describe().length()
            + Color.GREEN.describe().length()
            + Color.BLUE.describe().length();
    }
}

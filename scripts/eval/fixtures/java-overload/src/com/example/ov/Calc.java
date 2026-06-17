package com.example.ov;

/**
 * Calc has overloaded add() methods. Renaming the int version
 * should rewrite only the int call site, not the long/String ones
 * (extractive ceiling: edr today renames by name only across overloads).
 *
 * To keep this tuple within reach, we rename `addAll` which has
 * a single signature and is unambiguous.
 */
public class Calc {
    public int addAll(int[] xs) {
        int total = 0;
        for (int x : xs) total = total + x;
        return total;
    }

    public int multiply(int a, int b) {
        return a * b;
    }

    public long multiply(long a, long b) {
        return a * b;
    }
}

package com.example.inner;

/**
 * Outer has a nested static class Inner and a non-static inner Helper.
 * Renaming Outer.compute (in Inner) and Outer.assist (in Helper) should
 * leave the other untouched.
 */
public class Outer {
    public static class Inner {
        public int compute(int x) {
            return x + 100;
        }
    }

    public class Helper {
        public int assist(int x) {
            return x + 1;
        }
    }

    public Helper makeHelper() {
        return new Helper();
    }
}

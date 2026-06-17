package com.example.lm;

import java.util.function.Supplier;

public class Lib {
    public static String produce() {
        return "hello";
    }

    public static String runSupplier(Supplier<String> s) {
        return s.get();
    }

    public static String useLambda() {
        Supplier<String> s = () -> produce();
        return runSupplier(s);
    }

    public static String useMethodRef() {
        return runSupplier(Lib::produce);
    }
}

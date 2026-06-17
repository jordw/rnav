package com.example.ov;

public class Main {
    public static void main(String[] args) {
        Calc c = new Calc();
        System.out.println(c.addAll(new int[] {1, 2, 3}));
        System.out.println(c.multiply(2, 3));
        System.out.println(c.multiply(2L, 3L));
    }
}

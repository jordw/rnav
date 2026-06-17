package com.example.en;

public enum Color {
    RED,
    GREEN,
    BLUE;

    public String describe() {
        switch (this) {
            case RED: return "fire";
            case GREEN: return "grass";
            case BLUE: return "sky";
            default: return "?";
        }
    }
}

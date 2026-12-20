package com.example.billing;
public sealed interface Bill permits Invoice {
    int total();
    @SuppressWarnings("internal use") private void helper() {}
    @interface Rate { int value(); }
    enum Status { READY }
    record Price(int cents) { public Price { check(); } }
}
final class Invoice implements Bill { public int total() { return 0; } }
public class Service {
    public Service() {}
    public static final int LOW = 1, HIGH = 2;
    static int mutable;
    protected void hook() {}
    public void calculate(int i) { class Local {} }
    public void calculate(String s) {}
    Runnable task = new Runnable() { public void run() {} };
}

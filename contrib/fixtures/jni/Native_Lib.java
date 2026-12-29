package com.example;

public class Native_Lib {
    public native void plain();
    public native int add(int a, int b);
    public native void over(int a, String s);
    public native void over(long[] a, int[][] b);
    public native void over();
    public native void all(boolean z, byte b, char c, short s, int i, long j, float f, double d);
    public native void snake_case_name();
    public native void _leading();
    public native void dollar$name();
    public native void café();
    public native void 𝒳();
    public native void nested(Inner in, java.util.Map.Entry<String, String>[] e);
    public static class Inner {
        public native void run(Inner other);
    }
}

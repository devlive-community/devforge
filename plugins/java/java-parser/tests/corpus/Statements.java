package org.example.statements;

import java.io.*;
import java.util.*;

class Statements {
    int all(int[] values, Map<String, List<Integer>> map) throws IOException {
        int total = 0;
        outer:
        for (int i = 0, j = values.length - 1; i < j; i++, j--) {
            for (int k = i; ; k++) {
                if (k > j) continue outer;
                if (values[k] < 0) break outer;
                total += values[k];
                if (k == j) break;
            }
        }
        for (int i = total > 0 ? 1 : 2; i < 3; i++) total--;
        for (Map.Entry<String, List<Integer>> entry : map.entrySet()) {
            for (final Integer value : entry.getValue()) total ^= value;
        }
        while (total > 100) total /= 2;
        do {
            total++;
        } while (total % 3 != 0);
        assert total >= 0 : "negative: " + total;
        try (var in = new BufferedReader(new FileReader("a.txt"));
             Writer out = new StringWriter()) {
            out.write(in.readLine());
        } catch (FileNotFoundException | UnsupportedEncodingException e) {
            total = -1;
        } catch (final IOException e) {
            throw new UncheckedIOException(e);
        } finally {
            total |= 1;
        }
        synchronized (this) {
            total = ~total;
        }
        if (total == 0) ;
        else if (total == 1) {
            return 1;
        } else total = -total;
        label: {
            if (total < 0) break label;
            total <<= 1;
        }
        class Local {
            int twice(int v) { return v * 2; }
        }
        record Pair(int a, int b) {}
        enum Mode { ON, OFF }
        interface Op { int apply(int v); }
        Op op = new Local()::twice;
        total = op.apply(new Pair(total, 0).a());
        Object o = Mode.ON;
        int[] copy = values.clone(), more = new int[] {1, 2, 3};
        int[][] matrix = new int[3][];
        matrix[0] = new int[] {total};
        String s = (String) null;
        boolean b = o instanceof Mode && !(o instanceof String) || false;
        char c = (char) ('a' + 1);
        long l = (long) -1 + (int) +2;
        total += (copy.length + more.length) * matrix.length;
        this.<String>generic("x");
        Statements.super.hashCode();
        return b ? total : (int) l + c;
    }

    <T> T generic(T t) {
        return t;
    }
}

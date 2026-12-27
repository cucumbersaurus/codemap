package ok;

import java.sql.Connection;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.regex.Pattern;
import javax.sql.DataSource;
import javax.xml.parsers.DocumentBuilderFactory;

/** BadWorker 와 닮았지만 괜찮은 코드 */
public class OkWorker {
    private final Map<String, Integer> sizes = new ConcurrentHashMap<>();
    private final Map<String, Integer> plain = new HashMap<>();
    private final Object lock = new Object();
    private int done;

    void fill(List<String> keys) {
        ExecutorService pool = Executors.newFixedThreadPool(4);
        for (String key : keys) {
            pool.submit(() -> {
                Map<String, Integer> mine = new HashMap<>();
                mine.put(key, 1);
                sizes.put(key, key.length());
                synchronized (lock) {
                    plain.put(key, 1);
                    done++;
                }
            });
        }
        pool.shutdown();
    }

    void drop() {
        for (String key : sizes.keySet()) {
            if (key.isEmpty()) {
                sizes.remove(key);
            }
        }
    }

    int size(String key) {
        Integer n = plain.get(key);
        return n == null ? 0 : n;
    }

    boolean ping(DataSource dataSource) throws Exception {
        try (Connection c = dataSource.getConnection()) {
            return c.isValid(1);
        }
    }

    List<String> match(List<String> keys, List<String> rules) {
        List<String> out = new ArrayList<>();
        for (String rule : rules) {
            Pattern p = Pattern.compile(rule);
            for (String key : keys) {
                if (p.matcher(key).find()) {
                    out.add(key);
                }
            }
        }
        return out;
    }

    int rises(int[] xs) {
        int n = 0;
        for (int i = 0; i < xs.length - 1; i++) {
            if (xs[i + 1] > xs[i]) {
                n++;
            }
        }
        return n;
    }

    int pairs(int[] xs) {
        int n = 0;
        for (int i = 0; i < xs.length; i += 2) {
            n += xs[i] * xs[i + 1];
        }
        return n;
    }

    int ends(int[] xs) {
        int n = 0;
        for (int i = 0; i < xs.length; i++) {
            if (i + 1 < xs.length && xs[i + 1] == 0) {
                n++;
            }
        }
        return n;
    }

    boolean outside(int v) {
        return v < 0 || v > 100;
    }

    DocumentBuilderFactory xml() throws Exception {
        DocumentBuilderFactory f = DocumentBuilderFactory.newInstance();
        f.setFeature("http://apache.org/xml/features/disallow-doctype-decl", true);
        return f;
    }
}

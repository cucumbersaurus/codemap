package bad;

import java.sql.Connection;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.regex.Pattern;
import javax.sql.DataSource;
import javax.xml.parsers.DocumentBuilderFactory;

/** 여러 스레드와 자원을 잘못 다루는 자바 코드 */
public class BadWorker {
    private final Map<String, Integer> sizes = new HashMap<>();
    private int done;

    void fill(List<String> keys) {
        ExecutorService pool = Executors.newFixedThreadPool(4); // 기대: LeakPath
        for (String key : keys) {
            pool.submit(() -> {
                sizes.put(key, key.length()); // 기대: ThreadShared
                done++; // 기대: ThreadShared
            });
        }
    }

    int size(String key) {
        int n = sizes.get(key); // 기대: NullDeref
        return n;
    }

    void names(DataSource db) throws Exception {
        Connection c = db.getConnection();
        c.close();
    }

    boolean ping(DataSource dataSource) throws Exception {
        Connection c = dataSource.getConnection(); // 기대: LeakPath
        boolean ok = c.isValid(1);
        c.close();
        return ok;
    }

    List<String> match(List<String> keys, String rule) {
        List<String> out = new ArrayList<>();
        for (String key : keys) {
            if (Pattern.compile(rule).matcher(key).find()) { // 기대: LoopWaste
                out.add(key);
            }
        }
        return out;
    }

    int rises(int[] xs) {
        int n = 0;
        for (int i = 0; i < xs.length; i++) {
            if (xs[i + 1] > xs[i]) { // 기대: Bounds
                n++;
            }
        }
        return n;
    }

    String last(String[] parts) {
        return parts[parts.length]; // 기대: Bounds
    }

    boolean percent(int v) {
        return v >= 0 || v <= 100; // 기대: OddCondition
    }

    DocumentBuilderFactory xml() {
        DocumentBuilderFactory f = DocumentBuilderFactory.newInstance(); // 기대: WeakSecurity
        f.setNamespaceAware(true);
        return f;
    }
}

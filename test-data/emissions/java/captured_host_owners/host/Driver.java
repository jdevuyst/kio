import java.util.ArrayList;
import java.util.List;
import owners.Owners;
import owners.OwnersHost;
import owners.Shapes;

public final class Driver {
  static final class Alpha implements OwnersHost.Alpha<Boolean, Integer> {
    final int id;
    final List<String> events;
    Alpha(int id, List<String> events) { this.id = id; this.events = events; }
    public Integer ping() { events.add("alpha.ping:" + id); return id; }
    public Integer numberFromKio_(Integer value) { events.add("alpha.from:" + id); return value + id; }
    public Integer numberFromKio(Integer value) { events.add("alpha.method:" + id); return value; }
    public Integer numberToKio(Integer value) { events.add("alpha.to:" + id); return value - id; }
    public Boolean flagFromKio(Boolean value) { events.add("alpha.flag.from:" + id); return value; }
    public Boolean flagToKio(Boolean value) { events.add("alpha.flag.to:" + id); return value; }
  }
  static final class Beta implements OwnersHost.Beta<Boolean, Integer> {
    final int id;
    final List<String> events;
    Beta(int id, List<String> events) { this.id = id; this.events = events; }
    public Integer ping() { events.add("beta.ping:" + id); return id; }
  }
  static final class Host implements OwnersHost<Boolean, Integer> {
    final List<String> events;
    Alpha alpha;
    Beta beta;
    boolean failAlpha;
    boolean nullBeta;
    Host(List<String> events) { this.events = events; }
    public OwnersHost.Alpha<Boolean, Integer> alpha() {
      events.add("get.alpha");
      if (failAlpha) throw new IllegalStateException("alpha failure");
      return alpha;
    }
    public OwnersHost.Beta<Boolean, Integer> beta() {
      events.add("get.beta");
      return nullBeta ? null : beta;
    }
  }
  static void events(List<String> events, String... expected) {
    if (!events.equals(List.of(expected))) throw new AssertionError(events);
    events.clear();
  }
  public static void main(String[] args) {
    var events = new ArrayList<String>();
    var host = new Host(events);
    host.alpha = new Alpha(100, events); host.beta = new Beta(200, events);
    var first = Owners.create(host);
    events(events, "get.alpha", "get.beta");
    var escaped = first.alpha.callback();
    host.alpha = new Alpha(300, events); host.beta = new Beta(400, events);
    var second = Owners.create(host);
    events(events, "get.alpha", "get.beta");
    if (first.alpha.direct() != 100 || first.beta.direct() != 200) throw new AssertionError();
    if (second.alpha.direct() != 300 || second.beta.direct() != 400) throw new AssertionError();
    if (escaped.apply(new Shapes.Unit()) != 100) throw new AssertionError();
    if (first.alpha.collision(15) != 15) throw new AssertionError();
    if (first.alpha.literal() != 107 || second.alpha.literal() != 307) throw new AssertionError();
    if (!first.alpha.both(true) || !second.alpha.both(true)) throw new AssertionError();
    events(events, "alpha.ping:100", "beta.ping:200", "alpha.ping:300", "beta.ping:400", "alpha.ping:100", "alpha.method:100", "alpha.from:100", "alpha.from:300", "alpha.flag.to:100", "alpha.flag.to:300");
    host.failAlpha = true;
    try { Owners.create(host); throw new AssertionError("missing failure"); }
    catch (IllegalStateException expected) { events(events, "get.alpha"); }
    host.failAlpha = false; host.nullBeta = true;
    try { Owners.create(host); throw new AssertionError("missing null failure"); }
    catch (NullPointerException expected) { events(events, "get.alpha", "get.beta"); }
    System.out.println("captured host owners preserve their instances");
  }
}

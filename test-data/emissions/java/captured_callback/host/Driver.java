import probe.Probe;

public class Driver {
  static Probe open(String name) {
    return Probe.create(() -> () -> System.out.print(name));
  }

  public static void main(String[] args) {
    var a = open("A").api;
    var saved = a.capture();
    var b = open("B").api;
    b.deliver(saved);
    a.deliver(b.capture());
    b.deliver(saved);
    var chain = b.relay(saved);
    var c = open("C").api;
    c.deliver(chain);
    a.deliver(chain);
    b.deliver(c.relay(a.relay(chain)));
    System.out.println();
  }
}

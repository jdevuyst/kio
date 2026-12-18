import probe.Probe;
import probe.ProbeHost;
import probe.Shapes;

public class Driver {
  static Probe open(String name) {
    return Probe.create(() -> new ProbeHost.Api() {
      public void touch() { System.out.print(name); }

      public <A> Shapes.Fn1<A, A> decorate(Shapes.Fn1<A, A> callback) {
        System.out.print(name);
        return value -> {
          System.out.print("(");
          A result = callback.apply(value);
          System.out.print(")");
          return result;
        };
      }
    });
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
    b.resume(saved);
    System.out.println();
  }
}

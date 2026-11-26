import opaque_substitution.OpaqueSubstitutionHost;
import opaque_substitution.Shapes;
import java.util.ArrayList;
import java.util.List;

public final class Driver {
  private record Box<T>(Object value) {}

  private static final class Host implements OpaqueSubstitutionHost<Integer>, OpaqueSubstitutionHost.Api<Integer> {
    @Override public OpaqueSubstitutionHost.Api<Integer> api() { return this; }
    int unboxCalls;
    final List<List<Integer>> consumed = new ArrayList<>();

    @Override public Integer numberFromKio(Integer value) { return value; }
    @Override public Integer numberToKio(Integer value) { return value; }

    @Override public <T> T unbox(Shapes.Apply1<Shapes.Api.Box, T> boxed) {
      unboxCalls++;
      return (T) ((Box<?>) Shapes.Api.Box.Storage.toNative(boxed)).value();
    }

    @Override public Integer consume(Integer head, Integer tail) {
      consumed.add(List.of(head, tail));
      return head;
    }
  }

  public static void main(String[] args) {
    var host = new Host();
    var pkg = opaque_substitution.OpaqueSubstitution.create(host);
    Shapes.Apply1<Shapes.Api.Box, Shapes.Product<Integer, Integer>> direct =
        Shapes.Api.Box.Storage.fromNative(new Box<>(new Shapes.Product<Integer, Integer>(173, 409)));
    Shapes.Apply1<Shapes.Api.Box, Shapes.Product<Integer, Integer>> relayed =
        Shapes.Api.Box.Storage.fromNative(new Box<>(new Shapes.Product<Integer, Integer>(291, 617)));
    if (pkg.api.direct(direct) != 173) throw new AssertionError("direct result");
    if (pkg.api.throughRelay(relayed) != 291) throw new AssertionError("relay result");
    if (host.unboxCalls != 2) throw new AssertionError("unbox count");
    if (!host.consumed.equals(List.of(List.of(173, 409), List.of(291, 617)))) {
      throw new AssertionError("consumed payloads: " + host.consumed);
    }
    System.out.println("opaque structural substitution ok");
  }
}

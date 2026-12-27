import substitution.SubstitutionHost;
import substitution.Shapes;
import substitution.Shapes.Product;
import java.util.ArrayList;
import java.util.List;

public final class Substitution {
  private record Box<T>(Object value) {}
  private record ProductStorage(Shapes.Product<Integer, Shapes.Product<Integer, Integer>> value) {}
  private record SumStorage(Shapes.Sum<Integer, Shapes.Sum<Integer, Integer>> value) {}

  private static final class Host implements SubstitutionHost<Integer>, SubstitutionHost.Api<Integer> {
    @Override public SubstitutionHost.Api<Integer> api() { return this; }
    final List<String> events = new ArrayList<>();

    @Override public Integer i32FromKio(Integer value) { return value; }
    @Override public Integer i32ToKio(Integer value) { return value; }

    @Override public <T> Shapes.Apply1<Shapes.Api.Box, T> echo(
        Shapes.Apply1<Shapes.Api.Box, T> value) {
      events.add("echo");
      return value;
    }
  }

  private static Object payload(Shapes.Apply1<Shapes.Api.Box, ?> value) {
    if (Shapes.Api.Box.Storage.toNative(value) instanceof Box<?> box) return box.value();
    throw new AssertionError("foreign host storage");
  }

  private static void equal(Object actual, Object expected) {
    if (!expected.equals(actual)) throw new AssertionError(actual + " != " + expected);
  }

  private static void checkTriple(Product<Integer, Product<Integer, Integer>> value) {
    var fields = Product.asTuple3(value);
    equal(List.of(fields.item1(), fields.item2(), fields.item3()), List.of(11, 22, 33));
  }

  public static void main(String[] args) {
    var host = new Host();
    var pkg = substitution.Substitution.create(host);
    var triple = pkg.api.productValue();
    var nested = Product.of(11, 22, 33);
    equal(nested, triple);
    var quad = pkg.api.quad(11, true, 33, "last");
    var fields = Product.asTuple4(quad);
    if (!(fields instanceof Product.Tuple4(var first, var flag, var third, var last))) {
      throw new AssertionError("tuple view");
    }
    equal(List.of(first, flag, third, last), List.of(11, true, 33, "last"));
    equal(Product.of(first, flag, third, last), quad);
    Product<Integer, String> tail = Product.asTuple3(quad).item3();
    equal(tail, new Product<>(33, "last"));
    if (Product.asTuple3(Product.of(tail, flag, last)).item1() != tail) {
      throw new AssertionError("left product changed");
    }
    Shapes.Apply1<Shapes.Api.Box, Shapes.Product<Integer, Shapes.Product<Integer, Integer>>> generic =
        pkg.api.<Integer, Shapes.Product<Integer, Integer>>product(
            Shapes.Api.Box.Storage.fromNative(new Box<>(nested)));
    Shapes.Apply1<Shapes.Api.Box, Shapes.Product<Integer, Shapes.Product<Integer, Integer>>> result =
        pkg.api.concreteProduct(pkg.api.whole(Shapes.Api.Box.Storage.fromNative(new Box<>(triple))));
    equal(payload(result), new Shapes.Product<>(11, new Shapes.Product<>(22, 33)));

    var restored = pkg.api.abstractKeep(result);
    equal(payload(restored), triple);

    int[] calls = {0};
    var callbackResult = pkg.api.callback(value -> { calls[0]++; host.events.add("callback"); return value; }, generic);
    var later = pkg.api.returned(callbackResult);
    equal(calls[0], 1);
    equal(payload(later.apply(new Shapes.Unit())), nested);
    equal(payload(later.apply(new Shapes.Unit())), nested);
    equal(host.events, List.of("echo", "echo", "echo", "callback"));

    List<String> transport = new ArrayList<>();
    Shapes.Fn1<
        Shapes.Product<Integer, Shapes.Product<Integer, Integer>>,
        Shapes.Apply1<Shapes.Api.Box, Shapes.Product<Integer, Shapes.Product<Integer, Integer>>>> packProduct =
        value -> {
          checkTriple(value);
          transport.add("pack-product");
          return Shapes.Api.Box.Storage.fromNative(new Box<>(new ProductStorage(value)));
        };
    Shapes.Fn1<
        Shapes.Apply1<Shapes.Api.Box, Shapes.Product<Integer, Shapes.Product<Integer, Integer>>>,
        Shapes.Product<Integer, Shapes.Product<Integer, Integer>>> readProduct =
        value -> {
          if (!(payload(value) instanceof ProductStorage stored)) throw new AssertionError("product storage");
          checkTriple(stored.value());
          transport.add("read-product");
          return stored.value();
        };
    var productResult = pkg.api.concreteProductRoundtrip(packProduct, readProduct, triple);
    checkTriple(productResult);
    equal(transport, List.of("pack-product", "read-product"));

    List<Shapes.Sum<Integer, Shapes.Sum<Integer, Integer>>> sums = List.of(
        new Shapes.Left<Integer, Shapes.Sum<Integer, Integer>>(11),
        new Shapes.Right<Integer, Shapes.Sum<Integer, Integer>>(new Shapes.Left<Integer, Integer>(22)),
        new Shapes.Right<Integer, Shapes.Sum<Integer, Integer>>(new Shapes.Right<Integer, Integer>(33)));
    for (int index = 0; index < sums.size(); index++) {
      var expected = sums.get(index);
      var arm = index;
      Shapes.Fn1<
          Shapes.Sum<Integer, Shapes.Sum<Integer, Integer>>,
          Shapes.Apply1<Shapes.Api.Box, Shapes.Sum<Integer, Shapes.Sum<Integer, Integer>>>> packSum =
          value -> {
            equal(value, expected);
            transport.add("pack-sum-" + arm);
            return Shapes.Api.Box.Storage.fromNative(new Box<>(new SumStorage(value)));
          };
      Shapes.Fn1<
          Shapes.Apply1<Shapes.Api.Box, Shapes.Sum<Integer, Shapes.Sum<Integer, Integer>>>,
          Shapes.Sum<Integer, Shapes.Sum<Integer, Integer>>> readSum =
          value -> {
            if (!(payload(value) instanceof SumStorage stored)) throw new AssertionError("sum storage");
            equal(stored.value(), expected);
            transport.add("read-sum-" + arm);
            return stored.value();
          };
      equal(pkg.api.concreteSumRoundtrip(packSum, readSum, expected), expected);
    }
    equal(transport, List.of("pack-product", "read-product",
        "pack-sum-0", "read-sum-0", "pack-sum-1", "read-sum-1", "pack-sum-2", "read-sum-2"));
    System.out.println("host constructor substitution ok");
  }
}

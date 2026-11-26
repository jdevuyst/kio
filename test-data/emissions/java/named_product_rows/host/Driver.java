import row_probe.RowProbe;
import row_probe.RowProbeHost;
import row_probe.Shapes;

public final class Driver {
  private static final class Host implements RowProbeHost<String>, RowProbeHost.Api<String> {
    @Override public RowProbeHost.Api<String> api() { return this; }
    @Override public String textFromKio(String value) { return value; }
    @Override public String textToKio(String value) { return value; }
  }

  private static void expectFactoryFields(Class<?> row, String... names) {
    var factory = java.util.Arrays.stream(row.getDeclaredMethods())
        .filter(method -> method.getName().equals("of")).findFirst().orElseThrow();
    var actual = java.util.Arrays.stream(factory.getParameters())
        .map(java.lang.reflect.Parameter::getName).toList();
    if (!actual.equals(java.util.List.of(names))) throw new AssertionError(actual);
  }

  public static void main(String[] args) {
    expectFactoryFields(Shapes.Api.Contact.class, "name", "email");
    expectFactoryFields(Shapes.Api.WithProtected.class, "name", "protected_");
    var pkg = RowProbe.create(new Host());
    Shapes.Product<Shapes.Api.Name<String>, Shapes.Apply1<Shapes.Api.Email<String>, Integer>>
        product = Shapes.Api.Contact.of("Ada", 17);
    Shapes.Apply1<Shapes.Api.Box,
        Shapes.Product<Shapes.Api.Name<String>, Shapes.Apply1<Shapes.Api.Email<String>, Integer>>>
        opaque = Shapes.Api.Box.Storage.fromNative(product);
    if (pkg.api.keep(opaque) != opaque) throw new AssertionError("opaque round trip");
    var row = new Shapes.Api.Contact<>(product);
    if (!row.name().equals("Ada") || row.email() != 17) throw new AssertionError("named fields");

    var secret = new Shapes.Api.WithSecret<>(Shapes.Api.WithSecret.of("Ada", "hidden"));
    Shapes.Api.Secret<String> exact = secret.secret();
    if (exact == null) throw new AssertionError("opaque secret");
    var guarded = pkg.api.makeProtected("visible");
    var protectedRow =
        new Shapes.Api.WithProtected<>(Shapes.Api.WithProtected.of("Ada", guarded));
    if (!protectedRow.protected_().equals("visible")) throw new AssertionError("public projection");
    if (Shapes.Api.CompactRow_.Companion.class.getEnclosingClass() != Shapes.Api.CompactRow_.class) {
      throw new AssertionError("source holder collision");
    }
    var otherRow = new Shapes.Api.CompactRow<>(Shapes.Api.CompactRow.of("Ada", "hidden"));
    Shapes.Api.Secret<String> otherExact = otherRow.secret();
    if (otherExact == null) throw new AssertionError("displaced name collision");
    if (Shapes.Api.FreshRow.Companion.class.getEnclosingClass() != Shapes.Api.FreshRow.class) {
      throw new AssertionError("same-epoch holder collision");
    }
    var fresh = new Shapes.Api.FreshRow_<>(Shapes.Api.FreshRow_.of("Ada", guarded));
    if (!fresh.protected_().equals("visible")) throw new AssertionError("same-epoch row collision");
    var companions = new Shapes.Api.CompanionPair<>(Shapes.Api.CompanionPair.of());
    if (companions.companion() == null || companions.apiFreshRowCompanion() == null) {
      throw new AssertionError("statically unit fields");
    }
    var unit = new Shapes.Unit();
    var genericUnit = new Shapes.Api.Contact<>(Shapes.Api.Contact.of("Ada", unit));
    if (genericUnit.email() != unit) throw new AssertionError("generic unit argument");
    var token = new Object();
    var packed = new Shapes.Api.WithPack<>(Shapes.Api.WithPack.of("Ada", token));
    var continuation = new Shapes.Callbacks.PackOpeningInput<Integer>() {
      public <T> Shapes.Fn1<T, Integer> advance() {
        return value -> {
          if (value != token) throw new AssertionError("existential witness");
          return 31;
        };
      }
    };
    if (packed.pack().<Integer>advance().apply(continuation) != 31) {
      throw new AssertionError("row opened an existential incorrectly");
    }
    System.out.println("named product rows ok");
  }
}

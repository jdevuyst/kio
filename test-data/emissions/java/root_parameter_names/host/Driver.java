import java.lang.reflect.TypeVariable;
import java.util.Arrays;
import java.util.List;
import probe.Probe;
import probe.ProbeHost;

public final class Driver {
  record Label(String value) {}

  static final class Host implements ProbeHost<Boolean, Integer, Object, Label, Long>,
      ProbeHost.Contacts<Boolean, Integer, Object, Label, Long> {
    public ProbeHost.Contacts<Boolean, Integer, Object, Label, Long> contacts() { return this; }
    public <Payload> Payload inspect(Payload value) { return value; }
    public Label stringFromKio(String value) { return new Label(value); }
    public String stringToKio(Label value) { return value.value(); }
  }

  static void checkParameters(TypeVariable<?>[] parameters) {
    var actual = Arrays.stream(parameters).map(TypeVariable::getName).toList();
    if (!actual.equals(List.of("AlphaText", "AlphaText_", "ContactsContacts", "ContactsString", "Text"))) {
      throw new AssertionError(actual);
    }
  }

  public static void main(String[] args) throws ReflectiveOperationException {
    checkParameters(Probe.class.getTypeParameters());
    checkParameters(ProbeHost.class.getTypeParameters());
    checkParameters(ProbeHost.Contacts.class.getTypeParameters());
    checkParameters(Probe.class.getMethod("create", ProbeHost.class).getTypeParameters());
    var pkg = Probe.create(new Host());
    var api = pkg.contacts.getClass();
    var provider = ProbeHost.Contacts.class;
    for (var method : List.of(api.getMethod("echo", Object.class), provider.getMethod("inspect", Object.class))) {
      var variable = method.getTypeParameters()[0];
      if (!variable.getName().equals("Payload") || !method.getGenericReturnType().equals(variable)
          || !method.getGenericParameterTypes()[0].equals(variable)) throw new AssertionError(method);
    }
    if (!api.getMethod("generic", Object.class).getTypeParameters()[0].getName().equals("Text_")
        || !provider.getMethod("former", Object.class).getTypeParameters()[0].getName().equals("PastValue")
        || !Arrays.stream(api.getMethod("KioItem_native", Object.class, Object.class).getTypeParameters())
            .map(TypeVariable::getName).toList().equals(List.of("String__", "String_"))) {
      throw new AssertionError("lexical method parameters");
    }
    if (!pkg.contacts.echo(new Label("generic")).value().equals("generic")
        || pkg.contacts.KioItem_native(23, true) != 23
        || pkg.alpha.keep(17) != 17 || pkg.original.keep(43L) != 43L
        || !pkg.contacts.generic("method binder").equals("method binder")
        || !pkg.contacts.literal().equals(new Label("Ada"))) {
      throw new AssertionError("host declaration selections");
    }
    System.out.println("source host parameters retain their declarations");
  }
}

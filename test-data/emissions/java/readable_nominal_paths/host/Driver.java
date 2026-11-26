import names.Names;
import names.NamesHost;
import names.Shapes;
import names.Shapes.Api.Token;

@SuppressWarnings("deprecation")
public final class Driver {
  static java.lang.Void bottom(Shapes.Api.Bottom<String> value) { return value.value(); }
  static Shapes.Api.Opaque<String> opaqueIdentity(Shapes.Api.Opaque<String> value) { return value; }

  private static final class Host implements NamesHost<String>, NamesHost.Api<String> {
    @Override public NamesHost.Api<String> api() { return this; }
    int relays;
    public String textFromKio(String value) { return value; }
    public String textToKio(String value) { return value; }
    public Token<String> relay(Token<String> value) { relays++; return value; }
  }

  public static void main(String[] args) {
    var host = new Host();
    var pkg = Names.create(host);
    Token<String> token = new Token<>("readable");
    if (pkg.api.round(token) != token || !token.value().equals("readable") || host.relays != 1) {
      throw new AssertionError("ordinary host and Kio roundtrip");
    }
    var nested = new Shapes.Api.Types.Token<String>();
    if (pkg.api.nestedRound(nested) != nested) throw new AssertionError("same leaf identity");
    new Shapes.Api.Types_<String>().value();
    Shapes.Api.FooBar__<String> words = new Shapes.Api.FooBar__<>();
    Shapes.Api.Foobar___<String> word = new Shapes.Api.Foobar___<>();
    words.value();
    word.value();
    Shapes.Api.FooBar.Token<String> moduleWords =
        new Shapes.Api.FooBar.Token<>();
    Shapes.Api.Foobar_.Token<String> moduleWord =
        new Shapes.Api.Foobar_.Token<>();
    moduleWords.value();
    moduleWord.value();
    Shapes.Api.KiomoduleTypes<String> moduleRole =
        new Shapes.Api.KiomoduleTypes<>();
    Shapes.Api.KiotypeShapes<String> typeRole =
        new Shapes.Api.KiotypeShapes<>();
    Shapes.Api.KionominalHost<String> nominalRole =
        new Shapes.Api.KionominalHost<>();
    moduleRole.value();
    typeRole.value();
    nominalRole.value();
    var chain = new Shapes.Api.Chain<String>(new Shapes.Left<Shapes.Unit, Shapes.Api.Chain<String>>(new Shapes.Unit()));
    if (pkg.api.chainRound(chain) != chain || !(chain.value() instanceof Shapes.Left<?, ?>)) {
      throw new AssertionError("recursive carrier identity");
    }
    var repeated = new Shapes.Api.Api_.Token<String>();
    if (pkg.api.repeatRound(repeated) != repeated) throw new AssertionError("ancestor escape");
    var reserved = new Shapes.Java.Class.Token<String>();
    if (pkg.api.reservedRound(reserved) != reserved) throw new AssertionError("reserved modules");
    pkg.java_.KioItem_class.java();
    new Shapes.Java.Class.Token<String>().value();
    var deep = new Shapes.A.A_.A__.A___.A____.A_____.A______.A_______.A________.A_________.A__________.A___________.A____________.A_____________.A______________.A_______________.A________________.A_________________.A__________________.A___________________.Token<String>();
    if (pkg.api.deepRound(deep) != deep) throw new AssertionError("bounded deep nominal");
    Shapes.Apply1<Shapes.Apply1<Shapes.Api.PickFirst<String>, String>, Shapes.Unit> picked =
        Shapes.Api.PickFirst.of("picked");
    if (!Shapes.Api.PickFirst.value(picked).equals("picked")) throw new AssertionError("generic indices");
    Shapes.Apply1<Shapes.Api.Phantom<String>, Integer> phantom = Shapes.Api.Phantom.of();
    if (Shapes.Api.Phantom.value(pkg.api.phantomRound(phantom)) == null) throw new AssertionError("static aliased Unit payload");
    Object storage = new Object();
    Shapes.Apply1<Shapes.Api.Box, Token<String>> boxed = Shapes.Api.Box.Storage.fromNative(storage);
    if (Shapes.Api.Box.Storage.toNative(pkg.api.boxRound(boxed)) != storage) throw new AssertionError("host storage");
    Shapes.Apply1<Shapes.Api.Storage, String> stored = Shapes.Api.Storage.KioStorage.fromNative(storage);
    if (Shapes.Api.Storage.KioStorage.toNative(pkg.api.storageRound(stored)) != storage) throw new AssertionError("helper ancestor");
    Shapes.Apply1<Shapes.A.A_.A__.A___.A____.A_____.A______.A_______.A________.A_________.A__________.A___________.A____________.A_____________.A______________.A_______________.A________________.A_________________.A__________________.A___________________.Box, String> deepBox = Shapes.A.A_.A__.A___.A____.A_____.A______.A_______.A________.A_________.A__________.A___________.A____________.A_____________.A______________.A_______________.A________________.A_________________.A__________________.A___________________.Box.Storage.fromNative(storage);
    if (Shapes.A.A_.A__.A___.A____.A_____.A______.A_______.A________.A_________.A__________.A___________.A____________.A_____________.A______________.A_______________.A________________.A_________________.A__________________.A___________________.Box.Storage.toNative(pkg.api.deepBoxRound(deepBox)) != storage) throw new AssertionError("bounded deep host");
    new Shapes.Api.Object<String>().value();
    new Shapes.Api.String<String>().value();
    new Shapes.Api.Void<String>().value();
    new Shapes.Api.Deprecated<String>().value();
    new Shapes.Api.SuppressWarnings<String>().value();
    new Shapes.Api.Shapes_<String>().value();
    new Shapes.Api.Product<String>().value();
    new Shapes.Api.Apply1<String>().value();
    Shapes.Api.Gone gone = null;
    try { host.archived(gone); throw new AssertionError("retained default did not trap"); }
    catch (IllegalStateException expected) { }
    System.out.println("readable nominal paths ok");
  }
}

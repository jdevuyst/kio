import app.App;
import app.Shapes;

public final class Driver {
  public static void main(String[] args) {
    var pkg = App.create();
    Shapes.KioRuntime.Token runtime = new Shapes.KioRuntime.Token();
    Shapes.Object.Token object = new Shapes.Object.Token();
    Shapes.String.Token string = new Shapes.String.Token();
    if (pkg.kioRuntime.echo(runtime) != runtime || pkg.object.echo(object) != object ||
        pkg.string.echo(string) != string) throw new AssertionError("wrong nominal identity");
    System.out.println("source modules coexist with Java runtime names");
  }
}

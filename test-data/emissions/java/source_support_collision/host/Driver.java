import app.App;
import app.AppHost;
import app.Shapes;
public final class Driver implements AppHost<String>, AppHost.Product<String> {
  public AppHost.Product<String> product() { return this; }
  public String textFromKio(String value) { return value; }
  public String textToKio(String value) { return value; }
  public static void main(String[] args) {
    var pkg = App.create(new Driver());
    var api = pkg.product;
    App.Shapes__<String> first = pkg.shapes;
    App.Shapes_<String> second = pkg.shapes_;
    first.echo(new Shapes.Shapes__.First<String>());
    second.echo(new Shapes.Shapes_.Second<String>());
    Shapes.Product.Shapes_<String> literal = new Shapes.Product.Shapes_<>();
    api.take(new Shapes.Product.Shapes__<>(), literal).value();
    Shapes.Product.Pair<String> pair = new Shapes.Product.Pair<>(new Shapes.Product_<>("left", "right"));
    var result = api.echo(pair).value();
    if (!result.left().equals("left") || !result.right().equals("right")) throw new AssertionError("pair");
    if (!api.text().equals("Shapes.Product")) throw new AssertionError("source text changed");
    System.out.println("source and support types coexist");
  }
}

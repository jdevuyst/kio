import app.App;
import app.Shapes;

public final class Driver {
  public static void main(String[] args) {
    App.create();
    Shapes.Survivor.FooBar_ survivor = new Shapes.Survivor.FooBar_();
    Shapes.Renewed.FooBar renewed = new Shapes.Renewed.FooBar();
    if (survivor.value() == null || renewed.value() == null) throw new AssertionError("missing unit");
    System.out.println("surviving and reintroduced class names follow their episodes");
  }
}

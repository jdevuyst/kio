import app.App;
import app.AppHost;
import app.Shapes;
import app.Shapes.KioStorage.Storage.Box.KioStorage_;

public final class Driver {
  public static void main(String[] args) {
    var payload = new Object();
    var box = KioStorage_.<Shapes.Unit>fromNative(payload);
    var result = App.create(new AppHost() {}).kioStorage.storage.echo(box);
    if (KioStorage_.toNative(result) != payload) throw new AssertionError("wrong host storage");
    System.out.println("host storage avoids both enclosing names");
  }
}

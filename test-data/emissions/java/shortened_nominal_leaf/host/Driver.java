import app.App;
import app.Shapes.Contacts.Customercontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactc;

public final class Driver {
  public static void main(String[] args) {
    var api = App.create().contacts;
    var id = new Customercontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactcontactc();
    if (api.echo(id) != id) throw new AssertionError("lost nominal identity");
    System.out.println("shortened nominal stays in contacts");
  }
}

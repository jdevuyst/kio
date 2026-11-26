import contacts.ContactsHost;
import contacts.Shapes;
import contacts.Shapes.Contacts.ContactId;
import contacts.Shapes.Contacts.Email;
import contacts.Shapes.Contacts.Name;
import contacts.Shapes.Contacts.NotFound;

public final class Host implements ContactsHost<String>, ContactsHost.Contacts<String> {
  public ContactsHost.Contacts<String> contacts() { return this; }
  public String textFromKio(String value) { return value; }
  public String textToKio(String value) { return value; }
  public Shapes.Sum<Shapes.Product<Name<String>, Email<String>>, NotFound<String>> lookup(ContactId<String> id) {
    if (id.value().equals("1"))
      return new Shapes.Left<>(new Shapes.Product<>(new Name<>("Ada"), new Email<>("ada@example.test")));
    return new Shapes.Right<>(new NotFound<>());
  }
  public static void main(String[] args) {
    var host = new Host();
    var api = contacts.Contacts.create(host).contacts;
    var found = api.findContact(new ContactId<>("1"));
    if (!(found instanceof Shapes.Left(var person))) throw new AssertionError("missing contact");
    if (!person.left().value().equals("Ada")) throw new AssertionError("wrong name");
    if (!person.right().value().equals("ada@example.test")) throw new AssertionError("wrong email");
    if (!(api.findContact(new ContactId<>("0")) instanceof Shapes.Right<?, ?>)) throw new AssertionError("expected missing");
    System.out.println("contacts example ok");
  }
}

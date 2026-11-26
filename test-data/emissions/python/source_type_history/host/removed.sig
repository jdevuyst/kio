sig source_history v(4);

v(1) {
  nonbreaking {
    add {
      mod api {
        pub type { Name: . { pub mk; pub get } };
        pub type { Email: . { pub mk; pub get } };
        pub type Contact = Name & Email;
        pub type Zipped[A] = A & Email;
        pub type Address = Zipped[Contact];
        pub fn address(value: Address) -> Address;
        host fn lookup(id: Name) -> Contact | Email;
        pub fn run(id: Name) -> Contact | Email
      }
    }
  }
}
v(2) {
  nonbreaking {
    add {
      mod later {
        pub type { Lookup_result: . { pub mk; pub get } }
      }
    }
  }
}
v(3) {
  breaking {
    remove { api.lookup; api.run }
  }
}

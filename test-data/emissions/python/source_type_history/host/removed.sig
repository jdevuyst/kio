sig source_history v(4);

v(1) {
  breaking {
    add {
      mod api {
        host fn lookup(id: Name) -> Contact | Email;
      };
    };
  };
  nonbreaking {
    add {
      mod api {
        pub type { Name: . { pub mk; pub get } };
        pub type { Email: . { pub mk; pub get } };
        pub type Contact = Name & Email;
        pub type Zipped[A] = A & Email;
        pub type Address = Zipped[Contact];
        pub fn address(value: Address) -> Address;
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
    remove { api.run; }
  };
  nonbreaking {
    remove { api.lookup; }
  }
}

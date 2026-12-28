sig row_history v(4);

v(1) {
  nonbreaking {
    add {
      mod api {
        pub type { Name: . { pub mk; pub get } };
        pub type { Email: . { pub mk; pub get } }
      };
      mod api/child {
        import api { type Name; type Email };
        pub type Record = Name & Email
      }
    }
  }
}
v(2) {
  nonbreaking {
    add {
      mod api {
        pub fn child()
      }
    }
  }
}

v(3) {
  breaking {
    remove {
      api/child.Record
    }
  }
}

sig app v(6);
v(1) {
  breaking { add { mod api { host fn first(); host fn second(); } } };
  nonbreaking { add { mod api { pub fn return_(); pub fn return__(); } } }
}
v(2) { nonbreaking { add { mod api { pub fn return(); } } } }
v(3) { breaking { remove { api.return_; } } }
v(4) { breaking { remove { api.return; } } }
v(5) { nonbreaking { add { mod api { pub fn return(); } } } }

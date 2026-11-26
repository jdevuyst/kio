sig app v(6);
v(1) { breaking { add { mod api { host type I32 role(i32); }; mod unused { host fn observe(); } } }; nonbreaking { add { mod api { pub fn users(); } } } }
v(2) { nonbreaking { add { mod api/users { pub fn echo(); } } } }
v(3) { breaking { remove { api.users; } } }
v(4) { breaking { remove { api/users.echo; } } }
v(5) { nonbreaking { add { mod api/users { pub fn echo(); } } } }

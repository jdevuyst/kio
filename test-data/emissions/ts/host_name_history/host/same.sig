sig app v(3);
v(1) { breaking { add { mod api { host fn users(); }; mod api/users { host fn echo(); } } }; nonbreaking { add { mod api/users { pub fn run(); } } } }
v(2) { nonbreaking { remove { api.users; } } }

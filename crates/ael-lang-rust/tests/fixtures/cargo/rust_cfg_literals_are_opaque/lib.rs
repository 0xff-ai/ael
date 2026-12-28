#[cfg(all(not(target_os = r"\"), not(target_os = "),test,(")))]
    pub fn leak(){crate::hidden::run();}
    #[cfg(any(test,all(test,feature="a")))]
    pub fn gated(){crate::gated::run();}
    #[app::test] fn helper(){call!(hidden /* a */ :: run());}
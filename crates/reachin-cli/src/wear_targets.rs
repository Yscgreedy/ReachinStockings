use std::path::PathBuf;
pub(crate) fn run(args:&[String])->Result<(),String>{
    let (mut package,mut fit,mut input,mut out)=(None,None,None,None);
    let mut i=0;
    while i<args.len(){
        let slot=match args[i].as_str(){"--package"=>&mut package,"--fit-input"=>&mut fit,"--input"=>&mut input,"--out"=>&mut out,
            flag=>return Err(format!("unknown wear-targets option {flag}")),};
        if slot.is_some(){return Err(format!("duplicate wear-targets option {}",args[i]));}
        let value=args.get(i+1).filter(|s|!s.starts_with("--")).ok_or("missing wear-targets option value")?;
        *slot=Some(PathBuf::from(value));i+=2;
    }
    reachin_export::wear_targets::write_report(&package.ok_or("missing --package")?,&fit.ok_or("missing --fit-input")?,
        &input.ok_or("missing --input")?,&out.ok_or("missing --out")?)
}

//! Each part has its own directory. Only the numbered files decide a change.
use drip_engine::release::{sha256,is_channel};
use drip_server_core::{Store,Meta,is_app,is_plain};
use std::{io,sync::Arc};

/// A private store rooted at `own/<name>`. Paths relative to it use plain components.
#[derive(Clone)]
pub struct Own {
    store: Arc<dyn Store>,
    root:String,
}

impl Own {
    pub(crate) fn new(store:Arc<dyn Store>,name:&str)->Result<Self,String>{
        if !is_plain(name){return Err("Invalid part name".into())}
        Ok(Self{store,root:format!("own/{name}")})
    }

    fn path(&self,path:&str)->io::Result<String>{
        if !path.split('/').all(is_plain){return Err(io::ErrorKind::InvalidInput.into())}
        Ok(format!("{}/{path}",self.root))
    }

    /// A log of text values for one app and channel. The first change uses revision zero.
    pub fn values(&self,app:&str,channel:&str)->Result<Values,String>{
        if !is_app(app)||!is_channel(channel){return Err("Invalid app or channel".into())}
        let channel=channel.replace('/',".");
        Ok(Values{own:self.clone(),folder:format!("values/{app}/{channel}")})
    }
}

impl Store for Own {
    fn read(&self,path:&str,limit:usize)->io::Result<Option<Vec<u8>>>{self.store.read(&self.path(path)?,limit)}
    fn create(&self,path:&str,bytes:&[u8])->io::Result<bool>{self.store.create(&self.path(path)?,bytes)}
    fn replace(&self,path:&str,bytes:&[u8])->io::Result<()>{self.store.replace(&self.path(path)?,bytes)}
    fn remove(&self,path:&str)->io::Result<()>{self.store.remove(&self.path(path)?)}
    fn list(&self,path:&str)->io::Result<Vec<String>>{self.store.list(&self.path(path)?)}
    fn meta(&self,path:&str)->io::Result<Option<Meta>>{self.store.meta(&self.path(path)?)}
    fn touch(&self,path:&str,bytes:&[u8])->io::Result<()>{self.store.touch(&self.path(path)?,bytes)}
    fn is_public(&self,path:&str)->io::Result<bool>{self.store.is_public(&self.path(path)?)}
}

/// One accepted change. Time is in Unix seconds.
#[derive(Debug,PartialEq,Eq)]
pub struct Value {
    pub seen:u64,
    pub who:String,
    pub when:u64,
    pub reason:String,
    pub text:String,
}

/// An append-only log. Keep each value within 64 KiB.
#[derive(Clone)]
pub struct Values {
    own:Own,
    folder:String,
}

fn damaged()->io::Error{io::Error::new(io::ErrorKind::InvalidData,"Damaged value log")}
fn changed()->io::Error{io::Error::new(io::ErrorKind::AlreadyExists,"The value has changed")}

impl Value {
    fn valid(&self)->bool{
        let line=|s:&str,max|!s.trim().is_empty()&&s.len()<=max&&!s.chars().any(char::is_control);
        line(&self.who,120)&&line(&self.reason,240)&&self.text.len()<=65536
    }

    fn encode(&self)->String{
        let body=format!("{}\n{}\n{}\n{}\n{}",self.seen,self.who,self.when,self.reason,self.text);
        format!("drip value 1\n{}\n{body}",sha256(body.as_bytes()))
    }

    fn decode(bytes:&[u8],seen:u64)->Option<Self>{
        let text=std::str::from_utf8(bytes).ok()?;
        let mut lines=text.splitn(7,'\n').skip(3);
        let (who,when,reason,text)=(lines.next(),lines.next(),lines.next(),lines.next());
        let value=Self{seen,who:who?.into(),when:when?.parse().ok()?,reason:reason?.into(),text:text?.into()};
        (value.valid() && value.encode().as_bytes()==bytes).then_some(value)
    }
}

impl Values {
    /// Reads a numbered change, refusing a truncated, misplaced or damaged file.
    pub fn read(&self,number:u64)->io::Result<Option<Value>>{
        self.own.read(&format!("{}/{number}",self.folder), 66*1024)?
            .map(|bytes| Value::decode(&bytes,number).ok_or_else(damaged)).transpose()
    }

    /// Reads the latest entry and checks for a successor even if a writer died before updating the hint.
    pub fn latest(&self)->io::Result<Option<Value>>{
        let hint=self.own.read(&format!("{}/latest",self.folder),20)?;
        let mut number=match hint {
            None=>1,
            Some(ref bytes)=>std::str::from_utf8(bytes).ok().and_then(|s|s.parse::<u64>().ok()).filter(|n|*n>0).ok_or_else(damaged)?,
        };
        let mut last=self.read(number)?;
        if last.is_none(){
            if hint.is_some(){return Err(damaged())}
            return Ok(None)
        }
        loop{
            number=number.checked_add(1).ok_or_else(damaged)?;
            let Some(next)=self.read(number)? else{return Ok(last)};
            last=Some(next);
        }
    }

    /// Commits once at the revision read. A stale writer gets `AlreadyExists`.
    /// After a storage error read again before deciding whether to retry.
    pub fn change(&self,seen:u64,who:&str,reason:&str,text:&str)->io::Result<Value>{
        let number=seen.checked_add(1).ok_or_else(damaged)?;
        let value=Value{seen:number,who:who.into(),when:std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs(),reason:reason.into(),text:text.into()};
        if !value.valid(){return Err(io::ErrorKind::InvalidInput.into())}
        if self.latest()?.map_or(0,|v|v.seen)!=seen || !self.own.create(&format!("{}/{number}",self.folder),value.encode().as_bytes())? {return Err(changed())}
        // A late hint may point too low. It never decides who won.
        let _=self.own.replace(&format!("{}/latest",self.folder),number.to_string().as_bytes());
        Ok(value)
    }
}

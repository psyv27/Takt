//! Local catalog search. Only already authorized loaded community/detail
//! records are indexed; no new directory endpoint or automatic voice join.
use crate::accounts::{self,Community,Channel};
use std::collections::BTreeMap;
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Hit{pub group:u64,pub channel:Option<u64>,pub voice:bool,pub name:String,pub community:String}
impl Hit{
    pub fn label(&self)->String{
        let detail=if let Some(id)=self.channel{format!("{} · {} · №{}",if self.voice{"Голосовой канал"}else{"Текстовый канал"},self.community,id)}
            else{format!("Сообщество · №{}",self.group)};
        format!("{}\n{detail}",self.name)
    }
}
fn fold(s:&str)->String{
    let mut out=String::with_capacity(s.len());
    for c in s.chars(){match c{
        'İ'|'ı'|'I'=>out.push('i'),'ß'|'ẞ'=>out.push_str("ss"),'ς'=>out.push('σ'),
        _=>out.extend(c.to_lowercase()),
    }}out
}
pub fn find(groups:&[Community],details:&BTreeMap<u64,Vec<Channel>>,query:&str)->Vec<Hit>{
    let q=fold(query);let terms=q.split_whitespace().collect::<Vec<_>>();
    let matches=|name:&str,group:&str,kind:&str|{
        let combined=fold(&format!("{name} {group} {kind}"));terms.iter().all(|t|combined.contains(t))
    };
    let mut hits=Vec::new();
    // On empty query list all authorized communities first; names always
    // accessible even when a community's detail has never been opened.
    for g in groups.iter().filter(|g|accounts::actual_member(&g.role)){
        if matches(&g.name,"","Сообщество"){hits.push(Hit{group:g.id,channel:None,voice:false,name:g.name.clone(),community:g.name.clone()});}
    }
    for g in groups.iter().filter(|g|accounts::actual_member(&g.role)){
        if let Some(channels)=details.get(&g.id){for c in channels{
            let kind=if c.voice{"Голосовой канал"}else{"Текстовый канал"};
            if matches(&c.name,&g.name,kind){hits.push(Hit{group:g.id,channel:Some(c.id),voice:c.voice,name:c.name.clone(),community:g.name.clone()});}
        }}
    }
    // Bounded native control rows; original stable IDs distinguish duplicates.
    hits.truncate(2048);hits
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn fold_names_and_authorized_loaded_rooms_and_duplicates(){
        let group=|id,name:&str,role:&str|Community{id,name:name.into(),role:role.into()};
        let channel=|id,name:&str,voice|Channel{id,name:name.into(),voice};
        let groups=vec![group(1,"ИГРЫ", "member"),group(2,"İstanbul Friends","owner"),group(3,"Секрет","guest"),group(4,"Пустая","member")];
        let details=BTreeMap::from([(1,vec![channel(10,"Общий Чат",false),channel(11,"Гостиная",true)]),(2,vec![channel(20,"Общий чат",false),channel(21,"MƏTБƏX",true)]),(3,vec![channel(30,"Чат",false)]),(99,vec![channel(100,"Чат",false)])]);
        assert_eq!(find(&groups,&details,"  оБЩИЙ   чат ").iter().map(|h|(h.group,h.channel)).collect::<Vec<_>>(),[(1,Some(10)),(2,Some(20))]);
        assert_eq!(find(&groups,&details,"istanbul").first().unwrap().group,2);
        assert_eq!(find(&groups,&details,"mətбəx")[0].channel,Some(21));
        assert!(find(&groups,&details,"секрет").is_empty());assert!(find(&groups,&details,"нет совпадения").is_empty());
        assert_eq!(find(&groups,&details,"").iter().filter(|h|h.channel.is_none()).count(),3);
        assert!(find(&groups,&details,"гостиная")[0].voice);
        assert!(find(&groups,&details,"чат").iter().all(|h|h.group==1||h.group==2));
    }
}

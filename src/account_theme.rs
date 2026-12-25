//! Native lightweight theme and responsive layout for the Account shell.
//! The approved Takt mockup uses a narrow server rail, channel sidebar,
//! central chat and participant rail; no renderer/webview or fake live data.
use super::*;

pub const TITLE:u32=0x191b26;
pub const RAIL:u32=0x12141e;
pub const SIDE:u32=0x1b1d2b;
pub const MAIN:u32=0x222433;
pub const VOICE_MAIN:u32=0x131521;
pub const HEADER:u32=0x282c37;
pub const ROSTER:u32=0x1a1c2b;
pub const SELECTED:u32=0x3f414e;
pub const INPUT_BG:u32=0x2f323f;
pub const LINE:u32=0x484956;
pub const ACCENT:u32=0x7d76fa;
pub const LAVENDER:u32=0x9187ff;
pub const TEXT:u32=0xf2f2f7;
pub const MUTED:u32=0xb8bbc7;
pub const DIM:u32=0x858899;
pub fn rgb(c:u32)->u32{(c&255)<<16|c&0xff00|c>>16}
#[derive(Clone,Copy,Debug)]
pub struct BoxR{pub x:i32,pub y:i32,pub w:i32,pub h:i32}
impl BoxR{
    pub fn new(x:i32,y:i32,w:i32,h:i32)->Self{Self{x,y,w:w.max(1),h:h.max(1)}}
    pub fn raw(self)->Rect{Rect{left:px(self.x),top:px(self.y),right:px(self.x+self.w),bottom:px(self.y+self.h)}}
}
#[derive(Clone,Copy)]
pub struct Layout{
    pub w:i32,pub h:i32,pub rail:i32,pub side:i32,pub roster:i32,pub main_x:i32,pub main_w:i32,
    pub text_count:usize,pub voice_count:usize,pub status_h:i32,
}
impl Layout {
    pub fn new(w:i32,h:i32)->Self{
        let rail=64;let side=if w>=1000{230}else{207};
        let roster=if w>=960{212}else{0};let main_x=rail+side;
        Self{w,h,rail,side,roster,main_x,main_w:(w-main_x-roster).max(190),text_count:0,voice_count:0,status_h:23}
    }
    pub fn roster_x(self)->i32{self.w-self.roster}
    pub fn content_h(self,signed:bool)->i32{self.h-if signed{34}else{0}}
    pub fn banner_h(self)->i32{if self.content_h(true)>=620{88}else{42}}
    pub fn media_canvas(self)->BoxR{
        let y=if self.roster>0{150}else{246};let h=self.content_h(true);let bottom=if self.roster>0{h-70}else{h-118};
        BoxR::new(self.main_x+14,y,self.main_w-28,(bottom-y).max(20))
    }
    pub fn client(self,id:i32,signed:bool,call:bool,roster_page:bool)->BoxR{
        let Self{w,h:full_h,rail,side,roster,main_x,main_w,text_count,voice_count,status_h}=self;
        let h=self.content_h(signed);
        let sx=rail+12;let sw=side-24;let mx=main_x;let mw=main_w;
        let right=self.roster_x();let footer=h-48;
        let form_w=(mw-48).clamp(236,500);let form_x=mx+(mw-form_w)/2;
        let card_w=(w-48).clamp(340,430);let card_x=(w-card_w)/2;
        let card_y=((h-485)/2).max(8);
        let fx=card_x+32;let fw=card_w-64;
        let panel_y=card_y+72;
        let voice_bottom=footer-if call{146}else{18};
        let banner_h=self.banner_h();
        let text_top=48+banner_h+69;
        let nav_space=(voice_bottom-text_top-32-35).max(68);
        let rows=(nav_space/34).max(2);
        let text_cap=((rows*5+8)/9).clamp(1,rows-1)*34;
        let text_h=(text_count.max(1).min(200) as i32*34).min(text_cap).max(34);
        let voice_top=text_top+text_h+32;
        let voice_h=(voice_count.max(1).min(200) as i32*34).min(((voice_bottom-voice_top-35).max(34)/34)*34).max(34);
        let join_y=(voice_top+voice_h+8).min(voice_bottom-33);
        let bw=(sw-8)/2;
        let rect=|x,y,w,h|BoxR::new(x,y,w,h);
        if !signed {
            return match id {
                LOGIN_TITLE=>rect(fx,panel_y,fw,34),
                LOGIN_HINT=>rect(fx,panel_y+40,fw,54),
                DEFAULT_SERVER|SERVER=>rect(fx,panel_y+97,fw-134,30),
                SWITCH_SERVER=>rect(fx+fw-128,panel_y+95,128,34),
                USER_LABEL=>rect(fx,panel_y+141,fw,22),
                USER=>rect(fx,panel_y+164,fw,30),
                PASSWORD_LABEL=>rect(fx,panel_y+205,fw,22),
                PASSWORD=>rect(fx,panel_y+228,fw,30),
                LOGIN=>rect(fx,panel_y+274,fw,40),
                REGISTER=>rect(fx,panel_y+323,fw,34),
                STATUS=>rect(fx,panel_y+363,fw,38),

                _=>rect(0,0,1,1),
            };
        }
        match id {
            GROUPS=>rect(7,66,rail-14,h-134),
            RAIL_PLUS=>rect(12,h-55,40,40),
            GROUP_LABEL=>rect(sx,7,sw,34),
            ROOM_SEARCH=>rect(sx,48+banner_h+4,bw,28),
            SOCIAL_NAV=>rect(sx+bw+8,48+banner_h+4,bw,28),
            CHANNEL_LABEL=>rect(sx,48+banner_h+38,sw,25),
            CHANNELS=>rect(sx-3,text_top,sw+6,text_h),
            VOICE_CHANNEL_LABEL=>rect(sx,text_top+text_h+4,sw,25),
            VOICE_CHANNELS=>rect(sx-3,voice_top,sw+6,voice_h),
            OPEN_CHAT=>rect(sx,join_y,sw,32),
            ACTOR=>rect(sx+32,footer+6,sw-75,37),
            SETTINGS=>rect(rail+side-43,footer+7,31,32),
            MEDIA_STATUS=>rect(sx,footer-145,sw,19),
            MEDIA_NAV=>rect(sx,footer-123,bw,28),
            MEDIA_STOP=>rect(sx+bw+8,footer-123,bw,28),
            VOICE_BAR=>rect(sx,footer-98,sw,31),
            VOICE_MIC=>rect(sx,footer-65,bw,29),
            VOICE_DEAF=>rect(sx+bw+8,footer-65,bw,29),
            VOICE_NAV=>rect(sx,footer-34,bw,29),
            VOICE_LEAVE=>rect(sx+bw+8,footer-34,bw,29),
            MEDIA_TITLE=>rect(mx+18,7,mw-30,35),
            MEDIA_CAMERA=>rect(mx+14,58,(mw-44)/3,31),
            MEDIA_SCREEN=>rect(mx+22+(mw-44)/3,58,(mw-44)/3,31),
            MEDIA_PROFILE=>rect(mx+30+(mw-44)/3*2,58,(mw-44)/3,31),
            MEDIA_INFO=>rect(mx+18,98,mw-36,46),
            MEDIA_SOURCES=>self.media_canvas(),
            MEDIA_STREAM_TITLE=>if roster>0{rect(right+14,12,roster-28,35)}else{rect(mx+18,146,mw-36,23)},
            MEDIA_STREAMS=>if roster>0{rect(right+8,50,roster-16,h-200)}else{rect(mx+18,172,mw-36,68)},
            MEDIA_PREVIEW=>rect(mx+18,h-55,mw-36,37),
            MEDIA_START=>rect(mx+18,h-55,(mw-44)/2,37),
            MEDIA_VIEW_TOGGLE=>rect(mx+26+(mw-44)/2,h-55,(mw-44)/2,37),
            MEDIA_WATCH=>if roster>0{rect(right+12,h-132,roster-24,34)}else{rect(mx+18,h-105,(mw-52)/3,32)},
            MEDIA_REQUEST=>if roster>0{rect(right+12,h-88,roster-24,34)}else{rect(mx+26+(mw-52)/3,h-105,(mw-52)/3,32)},
            MEDIA_DESKTOP_REQUEST=>if roster>0{rect(right+12,h-46,roster-24,34)}else{rect(mx+34+(mw-52)/3*2,h-105,(mw-52)/3,32)},
            MEDIA_REVOKE=>if roster>0{rect(right+12,h-88,roster-24,34)}else{rect(mx+26+(mw-52)/3,h-105,(mw-52)*2/3+8,32)},
            MEDIA_ALLOW=>if roster>0{rect(right+12,h-88,(roster-30)/2,34)}else{rect(mx+26+(mw-52)/3,h-105,(mw-52)/3,32)},
            MEDIA_DENY=>if roster>0{rect(right+18+(roster-30)/2,h-88,(roster-30)/2,34)}else{rect(mx+34+(mw-52)/3*2,h-105,(mw-52)/3,32)},
            CHAT_TITLE|VOICE_TITLE|SETTINGS_TITLE|EMPTY_TITLE|ROOM_TITLE|SOCIAL_TITLE=>rect(mx+18,7,mw-126,35),
            CHAT_REFRESH|ROOM_CLOSE|SOCIAL_CLOSE=>rect(mx+mw-100,9,84,31),
            CHAT_BACK=>rect(mx+mw-94,9,78,31),
            SOCIAL_FRIENDS|SOCIAL_REQUESTS|SOCIAL_BLOCKED|SOCIAL_DMS|SOCIAL_ME=>{
                let col=(mw-48)/5;rect(mx+12+(id-SOCIAL_FRIENDS)*(col+6),58,col,30)
            },
            SOCIAL_LOOK_LABEL=>rect(mx+18,95,mw-36,23),
            SOCIAL_LOOKUP=>rect(mx+18,119,mw-126,30),
            SOCIAL_FIND=>rect(mx+mw-102,119,84,30),
            SOCIAL_LIST=>rect(mx+12,157,mw-24,h-306),
            SOCIAL_SELECTED=>rect(mx+72,h-139,mw-94,24),
            SOCIAL_SELECTED_NOTE=>rect(mx+72,h-111,mw-94,28),
            SOCIAL_PRIMARY|SOCIAL_SECONDARY|SOCIAL_TERTIARY|SOCIAL_BLOCK_ACTION=>{
                let col=(mw-54)/4;rect(mx+18+(id-SOCIAL_PRIMARY)*(col+6),h-73,col,30)
            },
            SOCIAL_NOTE=>rect(mx+18,h-37,mw-36,34),
            PROFILE_HEADING=>rect(mx+120,76,mw-138,28),
            PROFILE_USER=>rect(mx+120,112,mw-138,28),
            PROFILE_DISPLAY_LABEL=>rect(mx+18,169,mw-36,24),
            PROFILE_DISPLAY=>rect(mx+18,195,(mw-36).min(580),32),
            PROFILE_ABOUT_LABEL=>rect(mx+18,242,mw-36,24),
            PROFILE_ABOUT=>rect(mx+18,268,(mw-36).min(580),32),
            PROFILE_ABOUT_VIEW=>rect(mx+18,181,mw-36,128),
            PROFILE_AVATAR=>rect(mx+18,321,132,32),
            PROFILE_AVATAR_REMOVE=>rect(mx+158,321,132,32),
            PROFILE_SAVE=>rect(mx+18,370,200,36),
            DM_OLDER=>rect(mx+18,58,130,30),
            DM_REFRESH=>rect(mx+156,58,108,30),
            DM_PRIVACY=>rect(mx+18,93,mw-36,29),
            DM_HISTORY=>rect(mx+10,126,mw-20,h-241),
            DM_PROMPT=>rect(mx+25,h-105,mw-132,21),
            DM_INPUT=>rect(mx+25,h-83,mw-132,38),
            DM_SEND=>rect(mx+mw-91,h-101,68,56),
            STATUS=>rect(mx+18,54,mw-36,status_h),
            CHAT_HISTORY=>rect(mx+10,58+status_h,mw-20,h-141-status_h),
            CHAT_PROMPT=>rect(mx+25,h-77,mw-132,20),
            CHAT_INPUT=>rect(mx+25,h-56,mw-132,29),
            CHAT_SEND=>rect(mx+mw-91,h-73,68,47),
            CHAT_NEW=>rect(mx+mw-132,54,114,28),
            CHAT_NOTE=>rect(mx+18,h-21,mw-35,18),
            VOICE_NOTE=>rect(mx+24,h-if roster>0{42}else{26},mw-48,if roster>0{34}else{22}),
            EMPTY_HINT=>rect(mx+26,(h/2-10).max(105),mw-52,56),
            ROSTER_TITLE=>if roster>0{rect(right+14,12,roster-28,35)}else{rect(mx+18,101,mw-36,27)},
            VOICE_MEMBERS=>if roster>0{rect(right+8,60,roster-16,h-if call{188}else{79})}
                else if roster_page {rect(mx+18,132,mw-36,h-270)}else{rect(0,0,1,1)},
            VOICE_PEER_TITLE=>if roster>0{rect(right+14,h-117,roster-81,25)}else{rect(mx+20,h-126,mw-108,25)},
            VOICE_GAIN_TEXT=>if roster>0{rect(right+roster-62,h-117,48,25)}else{rect(mx+mw-66,h-126,48,25)},
            VOICE_SLIDER=>if roster>0{rect(right+14,h-87,roster-28,27)}else{rect(mx+20,h-96,mw-40,27)},
            VOICE_PEER_MUTE=>if roster>0{rect(right+14,h-47,roster-28,32)}else{rect(mx+20,h-61,mw-40,29)},
            AUDIO_TAB|AUDIO_ACCOUNT_TAB=>rect(mx+mw-104,9,88,31),
            AUDIO_INPUT_LABEL=>rect(form_x,100,form_w,23),
            AUDIO_INPUT_LIST=>rect(form_x,128,form_w,98),
            AUDIO_OUTPUT_LABEL=>rect(form_x,246,form_w,23),
            AUDIO_OUTPUT_LIST=>rect(form_x,274,form_w,98),
            AUDIO_RESCAN=>rect(form_x,391,form_w,34),
            AUDIO_NOTE=>rect(form_x,438,form_w,65),
            SETTINGS_NOTE=>rect(form_x,104,form_w,32),
            ROLE=>rect(form_x,137,form_w,25),
            REFRESH=>rect(form_x,166,form_w,32),
            LOGOUT=>rect(form_x,204,(form_w-8)/2,32),
            LOGOUT_ALL=>rect(form_x+(form_w+8)/2,204,(form_w-8)/2,32),
            FORGET=>rect(form_x,242,form_w,32),
            GAME_NOTE=>rect(form_x,280,form_w,42),
            VALUE_LABEL=>rect(form_x,326,form_w,32),
            VALUE=>rect(form_x,358,form_w,31),
            CREATE_GROUP=>rect(form_x,398,(form_w-8)/2,32),
            JOIN_GROUP=>rect(form_x+(form_w+8)/2,398,(form_w-8)/2,32),
            CREATE_TEXT=>rect(form_x,436,(form_w-8)/2,32),
            CREATE_VOICE=>rect(form_x+(form_w+8)/2,436,(form_w-8)/2,32),
            CATALOG_NOTE=>rect(form_x,474,form_w,43),
            ROOM_QUERY_LABEL=>rect(mx+19,55,mw-38,20),
            ROOM_QUERY=>rect(mx+19,79,mw-38,32),
            ROOM_HINT=>rect(mx+19,117,mw-38,38),
            ROOM_RESULTS=>rect(mx+11,158,mw-22,h-220),
            ROOM_OPEN=>rect(mx+18,h-49,mw-36,34),
            PERF_GAME=>rect(9,full_h-30,189,26),
            PERF_RAM=>rect(211,full_h-27,148,25),
            PERF_NET=>rect(367,full_h-27,w-378,25),
            _=>rect(0,0,1,1)
        }
    }
}
pub unsafe fn fill(d:H,r:BoxR,c:u32){SetDCBrushColor(d,rgb(c));FillRect(d,&r.raw(),GetStockObject(18));}
pub unsafe fn rounded(d:H,r:BoxR,c:u32,radius:i32){
    let rect=r.raw();let b=SelectObject(d,GetStockObject(18));let pen=SelectObject(d,GetStockObject(8));
    SetDCBrushColor(d,rgb(c));RoundRect(d,rect.left,rect.top,rect.right,rect.bottom,px(radius*2),px(radius*2));
    SelectObject(d,b);SelectObject(d,pen);
}
pub unsafe fn raw_fill(d:H,r:Rect,c:u32){SetDCBrushColor(d,rgb(c));FillRect(d,&r,GetStockObject(18));}
pub unsafe fn raw_round(d:H,r:Rect,c:u32,radius:i32){
    let b=SelectObject(d,GetStockObject(18));let pen=SelectObject(d,GetStockObject(8));
    SetDCBrushColor(d,rgb(c));RoundRect(d,r.left,r.top,r.right,r.bottom,px(radius*2),px(radius*2));
    SelectObject(d,b);SelectObject(d,pen);
}
pub unsafe fn label(d:H,font:H,s:&str,mut r:Rect,c:u32,align:u32){
    let old=SelectObject(d,font);SetBkMode(d,1);SetTextColor(d,rgb(c));
    DrawTextW(d,wide(s).as_ptr(),-1,&mut r,0x800|0x20|4|align|0x8000);SelectObject(d,old);
}
pub unsafe fn wrap(d:H,font:H,s:&str,mut r:Rect,c:u32,align:u32){
    let old=SelectObject(d,font);SetBkMode(d,1);SetTextColor(d,rgb(c));
    DrawTextW(d,wide(s).as_ptr(),-1,&mut r,0x800|0x10|align);SelectObject(d,old);
}
pub unsafe fn font(size:i32,weight:i32)->H{
    CreateFontW(-px(size),0,0,0,weight,0,0,0,1,0,0,5,0,wide("Segoe UI").as_ptr())
}
pub unsafe fn waveform(d:H,cx:i32,cy:i32,color:u32){
    for (i,h) in [11,20,29,17,9].iter().enumerate(){rounded(d,BoxR::new(cx-13+i as i32*6,cy-*h/2,3,*h),color,2);}
}
pub unsafe fn mountains(d:H,r:BoxR) {
    // Original static landscape palette echoing the approved art, tiny native
    // geometry only; this is decorative, not a live avatar or shared screen.
    let BoxR{x,y,w,h}=r;
    for (i,c) in [0x454174,0x56518b,0x75689f,0x9c79b2,0xc596bd].iter().enumerate() {
        let t=i as i32*h/5;let bottom=(i as i32+1)*h/5;fill(d,BoxR::new(x,y+t,w,bottom-t),*c);
    }
    rounded(d,BoxR::new(x+w*78/100,y+8,22,22),0xf5dbc7,12);
    let old=SelectObject(d,GetStockObject(18));let pen=SelectObject(d,GetStockObject(8));
    for (color,contour) in [
        (0x7b6aaf,&[(0,55),(12,45),(21,64),(39,16),(47,28),(56,9),(73,44),(85,26),(100,54)][..]),
        (0x4c4a82,&[(0,52),(10,59),(23,33),(34,46),(44,28),(55,57),(72,36),(84,50),(100,32)][..]),
        (0x282c50,&[(0,66),(12,61),(23,75),(40,64),(54,80),(66,66),(81,75),(94,51),(100,61)][..]),
    ] {
        let mut points=[Point::default();12];let mut n=0;
        for &(u,v) in contour{points[n]=Point{x:px(x+w*u/100),y:px(y+h*v/100)};n+=1;}
        points[n]=Point{x:px(x+w),y:px(y+h)};points[n+1]=Point{x:px(x),y:px(y+h)};
        SetDCBrushColor(d,rgb(color));Polygon(d,points.as_ptr(),(n+2) as i32);
    }
    // Simple dark pine silhouettes in the foreground.
    for (at,height) in [(2,29),(10,20),(23,17),(74,19),(88,25),(96,32)] {
        let cx=x+w*at/100;let bottom=y+h;
        SetDCBrushColor(d,rgb(0x171b36));
        let points=[Point{x:px(cx),y:px(bottom-height)},Point{x:px(cx-7),y:px(bottom)},Point{x:px(cx+7),y:px(bottom)}];
        Polygon(d,points.as_ptr(),3);
    }
    SelectObject(d,old);SelectObject(d,pen);
}
pub fn initials(name:&str)->String{
    let words=name.split_whitespace().filter(|s|s.chars().next().is_some_and(char::is_alphanumeric)).collect::<Vec<_>>();
    let text=if words.len()>1{
        words.iter().filter_map(|s|s.chars().next()).take(2).flat_map(char::to_uppercase).collect::<String>()
    }else{words.first().map(|s|s.chars().take(2).flat_map(char::to_uppercase).collect()).unwrap_or_default()};
    if text.is_empty(){"?".to_owned()}else{text.chars().take(2).collect()}
}
pub fn avatar_color(name:&str)->u32{
    let choices=[0x514d92,0x4a6279,0x8a526c,0x39776f,0x6f568e,0x945c4d];
    let hash=name.bytes().fold(0usize,|acc,b|acc.wrapping_mul(31).wrapping_add(b as usize));
    choices[hash%choices.len()]
}
pub unsafe fn avatar(d:H,rect:Rect,font:H,name:&str){
    raw_round(d,rect,avatar_color(name),100);label(d,font,&initials(name),rect,TEXT,1);
}
#[link(name="gdi32")]
extern "system"{
    fn CreateEllipticRgn(left:i32,top:i32,right:i32,bottom:i32)->H;
    fn ExtSelectClipRgn(d:H,region:H,mode:i32)->i32;
    fn LPtoDP(d:H,points:*mut Point,count:i32)->i32;
    fn SaveDC(d:H)->i32;
    fn RestoreDC(d:H,id:i32)->i32;
}
pub unsafe fn avatar_image(d:H,rect:Rect,font:H,name:&str,frame:Option<&crate::screen::Frame>){
    avatar(d,rect,font,name);
    let Some(frame)=frame else{return};let (w,h)=frame.dimensions();
    if w!=128||h!=128{return}
    let save=SaveDC(d);if save==0{return}
    let mut points=[Point{x:rect.left,y:rect.top},Point{x:rect.right,y:rect.bottom}];
    if LPtoDP(d,points.as_mut_ptr(),2)==0{RestoreDC(d,save);return}
    let region=CreateEllipticRgn(points[0].x,points[0].y,points[1].x,points[1].y);
    if region!=0{
        if ExtSelectClipRgn(d,region,1)!=0{
            let info=VideoBitmap{size:40,width:w as i32,height:-(h as i32),planes:1,bits:32,compression:0,
                image_size:0,xppm:0,yppm:0,used:0,important:0,colors:[0]};
            StretchDIBits(d,rect.left,rect.top,rect.right-rect.left,rect.bottom-rect.top,0,0,w as i32,h as i32,frame.pixels().as_ptr(),&info,0,0xcc0020);
        }DeleteObject(region);
    }RestoreDC(d,save);
}
// Full background coverage is mandatory: a real Win32 BUTTON may erase
// itself to COLOR_BTNFACE before WM_DRAWITEM. Rounded corners must overwrite
// every pixel with the surrounding panel (including actual maximized windows).
pub fn control_background(id:i32,(signed,voice_page,wide):(bool,bool,bool))->u32{
    if !signed{
        return if matches!(id,USER|PASSWORD|SERVER){INPUT_BG}else{SIDE};
    }
    let center=if voice_page{VOICE_MAIN}else{MAIN};
    match id {
        GROUPS|RAIL_PLUS=>RAIL,
        GROUP_LABEL|CHANNEL_LABEL|VOICE_CHANNEL_LABEL|CHANNELS|VOICE_CHANNELS|VOICE_BAR|
        OPEN_CHAT|VOICE_MIC|VOICE_DEAF|VOICE_NAV|VOICE_LEAVE|MEDIA_NAV|MEDIA_STOP|MEDIA_STATUS|ROOM_SEARCH|SOCIAL_NAV=>SIDE,
        ACTOR|SETTINGS|PERF_GAME|PERF_RAM|PERF_NET=>TITLE,
        VOICE_MEMBERS|ROSTER_TITLE|VOICE_PEER_TITLE|VOICE_GAIN_TEXT|VOICE_SLIDER|VOICE_PEER_MUTE|MEDIA_STREAM_TITLE|MEDIA_STREAMS|MEDIA_WATCH|MEDIA_REQUEST|MEDIA_DESKTOP_REQUEST|MEDIA_REVOKE|MEDIA_ALLOW|MEDIA_DENY=>if wide{ROSTER}else{center},
        CHAT_INPUT|VALUE|CHAT_PROMPT|CHAT_SEND|AUDIO_INPUT_LIST|AUDIO_OUTPUT_LIST|MEDIA_SOURCES|ROOM_QUERY|SOCIAL_LOOKUP|PROFILE_DISPLAY|PROFILE_ABOUT|DM_INPUT|DM_PROMPT|DM_SEND=>INPUT_BG,
        CHAT_TITLE|VOICE_TITLE|SETTINGS_TITLE|EMPTY_TITLE|CHAT_REFRESH|CHAT_BACK|AUDIO_TAB|AUDIO_ACCOUNT_TAB|MEDIA_TITLE|ROOM_TITLE|ROOM_CLOSE|SOCIAL_TITLE|SOCIAL_CLOSE|SOCIAL_SELECTED|SOCIAL_SELECTED_NOTE=>HEADER,
        _=>center,
    }
}
pub unsafe fn button(item:&Draw,context:(bool,bool,bool)){
    let id=item.id as i32;let disabled=item.state&4!=0;let pressed=item.state&1!=0;
    let mut buf=[0u16;256];let n=GetWindowTextW(item.hwnd,buf.as_mut_ptr(),buf.len() as i32).max(0) as usize;
    let text=String::from_utf16_lossy(&buf[..n]);
    let primary=matches!(id,LOGIN|OPEN_CHAT|CHAT_SEND|MEDIA_START|MEDIA_PREVIEW|MEDIA_ALLOW|MEDIA_DESKTOP_REQUEST|ROOM_OPEN|SOCIAL_PRIMARY|SOCIAL_FIND|PROFILE_SAVE|DM_SEND)||text.starts_with("• ")||
        id==PERF_GAME&&(text.contains("Вкл.")||text.contains("активен"));
    let danger=matches!(id,VOICE_LEAVE|LOGOUT_ALL|MEDIA_STOP|MEDIA_REVOKE)||matches!(id,SOCIAL_BLOCK_ACTION|SOCIAL_TERTIARY|PROFILE_AVATAR_REMOVE)&&(text.starts_with("Блокировать")||text.starts_with("Удалить"));
    let bg=if disabled{0x303240}else if pressed{0x514a91}else if primary{ACCENT}else if danger{0x943c51}else if id==SETTINGS||id==RAIL_PLUS{0x353746}else{0x353743};
    let fg=if disabled{DIM}else{TEXT};
    raw_fill(item.dc,item.rect,control_background(id,context));
    raw_round(item.dc,item.rect,bg,7);
    let f=SendMessageW(item.hwnd,0x31,0,0) as H;
    label(item.dc,f,&text,item.rect,fg,1);
    if item.state&16!=0&&item.state&0x200==0{
        let mut r=item.rect;r.left+=px(3);r.top+=px(3);r.right-=px(3);r.bottom-=px(3);DrawFocusRect(item.dc,&r);
    }
}
#[repr(C)]
pub struct Notify{pub hwnd:H,pub id:usize,pub code:i32}
#[repr(C)]
pub struct CustomDraw{pub header:Notify,pub stage:u32,pub dc:H,pub rect:Rect,pub item:usize,pub state:u32,pub param:isize}
pub unsafe fn draw_slider(item:&CustomDraw,context:(bool,bool,bool)){
    let mut r=Rect::default();GetClientRect(item.header.hwnd,&mut r);
    let bg=control_background(VOICE_SLIDER,context);raw_fill(item.dc,r,bg);
    let mut channel=Rect::default();let mut thumb=Rect::default();
    SendMessageW(item.header.hwnd,0x41a,0,&mut channel as *mut Rect as isize); // TBM_GETCHANNELRECT
    SendMessageW(item.header.hwnd,0x419,0,&mut thumb as *mut Rect as isize); // TBM_GETTHUMBRECT
    let cy=(r.top+r.bottom)/2;let tx=(thumb.left+thumb.right)/2;
    let track=Rect{left:channel.left,top:cy-px(3),right:channel.right,bottom:cy+px(3)};
    raw_round(item.dc,track,SELECTED,3);
    raw_round(item.dc,Rect{right:tx.clamp(track.left+1,track.right.max(track.left+1)),..track},ACCENT,3);
    raw_round(item.dc,Rect{left:tx-px(7),top:cy-px(7),right:tx+px(7),bottom:cy+px(7)},TEXT,8);
    if GetFocus()==item.header.hwnd{let mut focus=r;focus.left+=1;focus.right-=1;focus.top+=1;focus.bottom-=1;DrawFocusRect(item.dc,&focus);}
}
#[repr(C)]
pub struct Measure{pub kind:u32,pub id:u32,pub item:u32,pub width:u32,pub height:u32,pub data:usize}
pub struct ChatRow {
    pub message_id:u64,pub username:String,pub timestamp:String,pub body:String,pub own:bool,pub continuation:bool,
}
pub fn split_message(body:&str,width:i32)->Vec<String>{
    // Win32 owner-drawn rows are limited to 255 physical pixels. Preserve
    // long multiline/Unicode messages by splitting into continuation rows.
    let line=(width.saturating_sub(90)/14).max(12) as usize;
    let max_chars=line*3;
    let chars=body.chars().collect::<Vec<_>>();
    let mut start=0;let mut out=Vec::new();
    while start<chars.len(){
        let mut end=(start+max_chars).min(chars.len());let mut breaks=0;
        for i in start..end{if chars[i]=='\n'{breaks+=1;if breaks==3{end=i+1;break;}}}
        if end<chars.len()&&chars[end-1]!='\n'&&!chars[end-1].is_whitespace(){
            if let Some(i)=(start+max_chars.min(end-start)/2..end).rev().find(|i|chars[*i].is_whitespace()){end=i+1;}
        }
        out.push(chars[start..end].iter().collect());start=end;
    }
    if out.is_empty(){out.push(String::new());}out
}
unsafe fn list_text(item:&Draw)->String{
    if item.item==u32::MAX{return String::new()}
    let n=SendMessageW(item.hwnd,0x18a,item.item as usize,0);
    if !(0..=1024).contains(&n){return String::new()}
    let mut buf=vec![0u16;n as usize+1];let len=SendMessageW(item.hwnd,0x189,item.item as usize,buf.as_mut_ptr() as isize);
    if len<0 || len as usize>n as usize{String::new()}else{String::from_utf16_lossy(&buf[..len as usize])}
}
#[link(name="user32")]
extern "system"{
    fn GetDC(w:H)->H;
    fn ReleaseDC(w:H,d:H)->i32;
}
pub unsafe fn measure_row(w:H,row:&ChatRow)->u32{
    let d=GetDC(w);if d==0{return px(70) as u32}
    let f=SendMessageW(w,0x31,0,0) as H;
    let old=SelectObject(d,f);
    let mut r=Rect::default();GetClientRect(w,&mut r);
    r.right=(r.right-px(74)).max(px(90));r.bottom=0;
    let body_width=r.right;
    DrawTextW(d,wide(&row.body).as_ptr(),-1,&mut r,0x800|0x10|0x400);
    SelectObject(d,old);ReleaseDC(w,d);
    let chars_per_line=(body_width/px(8)).max(1) as usize;
    let lines=row.body.lines().map(|line|line.chars().count().max(1).div_ceil(chars_per_line)).sum::<usize>().max(1);
    // Native list items have a platform height ceiling. Message text is
    // bounded separately; fallback calculation covers normal wrapping even
    // if an offscreen DC reports an incomplete measured rectangle.
    let padding=if row.continuation{px(6)}else{px(34)};
    (r.bottom.max(px((lines.min(50)*19) as i32))+padding).max(px(if row.continuation{25}else{55})).min(255) as u32
}
pub unsafe fn measure(w:H,item:&mut Measure){
    item.height=match item.id as i32{
        GROUPS=>px(59) as u32,
        CHANNELS|VOICE_CHANNELS=>px(34) as u32,
        VOICE_MEMBERS=>px(47) as u32,
        AUDIO_INPUT_LIST|AUDIO_OUTPUT_LIST=>px(30) as u32,
        MEDIA_STREAMS|MEDIA_SOURCES=>px(34) as u32,
        ROOM_RESULTS=>px(57) as u32,
        SOCIAL_LIST=>px(52) as u32,
        CHAT_HISTORY|DM_HISTORY if item.data!=0=>measure_row(GetDlgItem(w,item.id as i32),&*(item.data as *const ChatRow)),
        _=>px(38) as u32
    };
}
pub unsafe fn list(item:&Draw,bold:H,small:H){
    let id=item.id as i32;
    let background=if matches!(id,CHAT_HISTORY|DM_HISTORY){MAIN}else{control_background(id,RENDER_CONTEXT.with(|c|c.get()))};
    raw_fill(item.dc,item.rect,background);
    if item.item==u32::MAX{return}
    let use_font=SendMessageW(item.hwnd,0x31,0,0) as H;
    let selected=item.state&1!=0;
    let r=item.rect;
    if matches!(id,CHAT_HISTORY|DM_HISTORY) {
        if selected{raw_round(item.dc,r,0x2b2d40,5);}
        if item.data==0{return}
        let row=&*(item.data as *const ChatRow);
        if row.continuation{
            wrap(item.dc,use_font,&row.body,Rect{left:r.left+px(65),top:r.top+px(1),right:r.right-px(8),bottom:r.bottom-px(1)},TEXT,0);
            return;
        }
        let ar=Rect{left:r.left+px(13),top:r.top+px(5),right:r.left+px(49),bottom:r.top+px(41)};
        let img=if id==DM_HISTORY{PANEL.with(|p|p.try_borrow().ok().and_then(|slot|slot.as_ref().and_then(|a|{
            let id=if row.own{a.user.as_ref()?.id}else{a.social.dm.as_ref().filter(|v|v.can_send)?.peer};
            a.social.displayed_avatar(id).cloned()
        })))}else{None};
        avatar_image(item.dc,ar,bold,&row.username,img.as_deref());
        let header=Rect{left:r.left+px(65),top:r.top+px(3),right:r.right-px(7),bottom:r.top+px(23)};
        let mut name_size=header;
        let old=SelectObject(item.dc,bold);
        DrawTextW(item.dc,wide(&row.username).as_ptr(),-1,&mut name_size,0x800|0x20|0x400);
        SelectObject(item.dc,old);
        let name_right=(name_size.right+px(8)).min(header.right-px(100));
        label(item.dc,bold,&row.username,Rect{right:name_right,..header},if row.own{LAVENDER}else{0xc9bbff},0);
        label(item.dc,small,&row.timestamp,Rect{left:name_right+px(3),..header},MUTED,0);
        let body=Rect{left:r.left+px(65),top:r.top+px(24),right:r.right-px(8),bottom:r.bottom-px(3)};
        wrap(item.dc,use_font,&row.body,body,TEXT,0);return;
    }
    let value=list_text(item);
    if id==GROUPS {
        let width=px(44).min(r.right-r.left-px(4));let left=(r.left+r.right-width)/2;let top=r.top+px(6);
        if selected{raw_round(item.dc,Rect{left:r.left,top:r.top+px(9),right:r.left+px(3),bottom:r.bottom-px(9)},TEXT,2);}
        let ar=Rect{left,top,right:left+width,bottom:top+width};
        raw_round(item.dc,ar,if selected{ACCENT}else{avatar_color(&value)},if selected{12}else{100});
        label(item.dc,bold,&initials(&value),ar,TEXT,1);
    }else if id==VOICE_MEMBERS{
        if selected{raw_round(item.dc,Rect{left:r.left+px(2),top:r.top+px(2),right:r.right-px(2),bottom:r.bottom-px(2)},SELECTED,7);}
        let (name,detail)=value.split_once("    ·    ").unwrap_or((&value,""));
        let ar=Rect{left:r.left+px(4),top:r.top+px(6),right:r.left+px(36),bottom:r.top+px(38)};
        avatar(item.dc,ar,bold,name);
        label(item.dc,bold,name,Rect{left:r.left+px(43),top:r.top+px(2),right:r.right-px(3),bottom:r.top+px(23)},TEXT,0);
        label(item.dc,small,detail,Rect{left:r.left+px(43),top:r.top+px(23),right:r.right-px(3),bottom:r.bottom-px(3)},MUTED,0);
    }else if id==SOCIAL_LIST{
        if selected{raw_round(item.dc,Rect{left:r.left+px(3),top:r.top+px(2),right:r.right-px(3),bottom:r.bottom-px(2)},SELECTED,7);}
        let (name,detail)=value.split_once('\n').unwrap_or((&value,""));
        let image=PANEL.with(|p|p.try_borrow().ok().and_then(|slot|slot.as_ref().and_then(|a|{
            let row=a.social.rows.get(item.item as usize)?;row.avatar.then(||a.social.avatar(row.id,row.version)).flatten().cloned()
        })));
        let ar=Rect{left:r.left+px(9),top:r.top+px(7),right:r.left+px(47),bottom:r.top+px(45)};
        avatar_image(item.dc,ar,bold,name,image.as_deref());
        label(item.dc,bold,name,Rect{left:r.left+px(60),top:r.top+px(4),right:r.right-px(6),bottom:r.top+px(26)},TEXT,0);
        label(item.dc,small,detail,Rect{left:r.left+px(60),top:r.top+px(25),right:r.right-px(6),bottom:r.bottom-px(4)},MUTED,0);
    }else if id==ROOM_RESULTS {
        if selected{raw_round(item.dc,Rect{left:r.left+px(3),top:r.top+px(2),right:r.right-px(3),bottom:r.bottom-px(2)},SELECTED,7);}
        let (name,detail)=value.split_once('\n').unwrap_or((&value,""));
        let ar=Rect{left:r.left+px(8),top:r.top+px(10),right:r.left+px(44),bottom:r.top+px(46)};
        avatar(item.dc,ar,bold,name);
        // Two-line title and separate category/community, with native clipped
        // text protection and full original string retained in the list item.
        wrap(item.dc,bold,name,Rect{left:r.left+px(55),top:r.top+px(3),right:r.right-px(8),bottom:r.top+px(36)},TEXT,0);
        label(item.dc,small,detail,Rect{left:r.left+px(55),top:r.top+px(37),right:r.right-px(7),bottom:r.bottom-px(3)},MUTED,0);
    }else if matches!(id,AUDIO_INPUT_LIST|AUDIO_OUTPUT_LIST|MEDIA_SOURCES|MEDIA_STREAMS){
        let row=Rect{left:r.left+px(3),top:r.top+px(2),right:r.right-px(3),bottom:r.bottom-px(2)};
        if selected{raw_round(item.dc,row,0x5d568b,6);}
        label(item.dc,if selected{bold}else{use_font},&value,Rect{left:r.left+px(10),right:r.right-px(8),..r},if selected{TEXT}else{MUTED},0);
    }else{
        let row=Rect{left:r.left+px(2),top:r.top+px(2),right:r.right-px(2),bottom:r.bottom-px(2)};
        if selected{raw_round(item.dc,row,SELECTED,6);}
        let label_rect=Rect{left:r.left+px(10),top:r.top,right:r.right-px(6),bottom:r.bottom};
        label(item.dc,if selected{bold}else{use_font},&value,label_rect,if selected{TEXT}else{MUTED},0);
    }
}
#[repr(C)]
struct VideoBitmap{size:u32,width:i32,height:i32,planes:u16,bits:u16,compression:u32,image_size:u32,xppm:i32,yppm:i32,used:u32,important:u32,colors:[u32;1]}
#[link(name="gdi32")]
extern "system"{
    fn StretchDIBits(dc:H,dx:i32,dy:i32,dw:i32,dh:i32,sx:i32,sy:i32,sw:i32,sh:i32,bits:*const u8,
        info:*const VideoBitmap,usage:u32,op:u32)->i32;
}
pub fn media_image_rect(l:Layout,size:(u32,u32))->Option<Rect>{
    let c=l.media_canvas().raw();let (w,h)=size;
    if w==0||h==0||c.right-c.left<=2||c.bottom-c.top<=2{return None}
    let aw=c.right-c.left-2;let ah=c.bottom-c.top-2;
    let scale=(f64::from(aw)/f64::from(w)).min(f64::from(ah)/f64::from(h));
    let ow=(f64::from(w)*scale).floor() as i32;let oh=(f64::from(h)*scale).floor() as i32;
    let x=(c.left+c.right-ow)/2;let y=(c.top+c.bottom-oh)/2;
    Some(Rect{left:x,top:y,right:x+ow,bottom:y+oh})
}
unsafe fn paint_media(p:&Panel,d:H){
    let l=p.layout;let canvas=l.media_canvas();
    rounded(d,canvas,0x0f1019,11);
    if p.media.chooser{return}
    if let Some(frame)=p.media.shown_frame(){
        let (w,h)=frame.dimensions();
        if let Some(r)=media_image_rect(l,(w,h)){
            let info=VideoBitmap{size:40,width:w as i32,height:-(h as i32),planes:1,bits:32,compression:0,
                image_size:(w*h*4),xppm:0,yppm:0,used:0,important:0,colors:[0]};
            StretchDIBits(d,r.left,r.top,r.right-r.left,r.bottom-r.top,0,0,w as i32,h as i32,
                frame.pixels().as_ptr(),&info,0,0x00cc0020);
            if p.media.showing_local(){
                if let Some((x,y))=p.media.snapshot.as_ref().and_then(|s|s.pointer){
                    let xx=r.left+(i64::from(r.right-r.left-1)*i64::from(x)/65535) as i32;
                    let yy=r.top+(i64::from(r.bottom-r.top-1)*i64::from(y)/65535) as i32;
                    raw_round(d,Rect{left:xx-px(8),top:yy-px(8),right:xx+px(8),bottom:yy+px(8)},0x101019,10);
                    raw_round(d,Rect{left:xx-px(5),top:yy-px(5),right:xx+px(5),bottom:yy+px(5)},0xffd17a,8);
                }
            }
            let badge=if p.media.showing_local()&&p.media.live(){"● В ЭФИРЕ"}else if p.media.showing_local(){"ПРЕДПРОСМОТР"}else{"● ПРОСМОТР"};
            rounded(d,BoxR::new(canvas.x+7,canvas.y+7,132,24),if p.media.live(){0x943c51}else{0x303240},7);
            label(d,p.small,badge,BoxR::new(canvas.x+10,canvas.y+7,126,24).raw(),TEXT,1);
        }
    }else{
        let center=canvas.x+canvas.w/2;
        rounded(d,BoxR::new(center-26,canvas.y+canvas.h/2-50,52,52),0x39375a,26);
        waveform(d,center,canvas.y+canvas.h/2-24,LAVENDER);
        label(d,p.bold,"Нет кадра",BoxR::new(canvas.x+8,canvas.y+canvas.h/2+12,canvas.w-16,25).raw(),TEXT,1);
        label(d,p.small,"Выберите источник или трансляцию",BoxR::new(canvas.x+8,canvas.y+canvas.h/2+40,canvas.w-16,22).raw(),MUTED,1);
    }
}
pub unsafe fn background(p:&Panel,d:H){
    let l=p.layout;let signed=p.user.is_some();let call=p.voice.is_some();let h=l.content_h(signed);let w=l.w;let form=p.settings_open;
    fill(d,BoxR::new(0,0,w,l.h),if signed&&(p.voice_page||p.media.page)&&!form&&!p.social.visible(){VOICE_MAIN}else if signed{MAIN}else{RAIL});
    if !signed{
        let cw=(w-48).clamp(340,430);let x=(w-cw)/2;let y=((h-485)/2).max(8);
        rounded(d,BoxR::new(x-1,y-1,cw+2,(h-y-8).min(520)),LINE,17);
        rounded(d,BoxR::new(x,y,cw,(h-y-8).min(520)),SIDE,16);
        rounded(d,BoxR::new(w/2-24,y+12,48,48),ACCENT,24);waveform(d,w/2,y+36,TEXT);
        for id in [SERVER,USER,PASSWORD]{
            if id==SERVER&&!p.custom_server{continue}let r=l.client(id,false,false,false);
            rounded(d,BoxR::new(r.x-2,r.y-2,r.w+4,r.h+4),INPUT_BG,7);
        }
        return;
    }
    fill(d,BoxR::new(0,0,l.rail,h),RAIL);
    fill(d,BoxR::new(l.rail,0,l.side,h),SIDE);
    fill(d,BoxR::new(l.main_x,0,l.main_w,48),HEADER);
    fill(d,BoxR::new(l.main_x,48,l.main_w,1),LINE);
    if l.roster>0{fill(d,BoxR::new(l.roster_x(),0,l.roster,h),ROSTER);}
    rounded(d,BoxR::new(10,9,44,44),ACCENT,22);waveform(d,32,31,TEXT);
    fill(d,BoxR::new(17,59,30,1),LINE);
    let banner_h=l.banner_h();mountains(d,BoxR::new(l.rail,48,l.side,banner_h));
    fill(d,BoxR::new(l.rail,h-48,l.side,48),TITLE);
    fill(d,BoxR::new(l.rail,h-49,l.side,1),LINE);
    if let Some(user)=&p.user{avatar_image(d,BoxR::new(l.rail+10,h-41,32,32).raw(),p.bold,p.social.own.as_ref().map(|v|v.display_name.as_str()).unwrap_or(&user.username),p.social.displayed_avatar(user.id).map(|f|f.as_ref()));}
    if call{fill(d,BoxR::new(l.rail+7,h-196,l.side-14,1),LINE);}
    fill(d,BoxR::new(0,h,w,l.h-h),TITLE);
    fill(d,BoxR::new(0,h,w,1),LINE);
    if p.selected_peer().is_some(){
        if l.roster>0{fill(d,BoxR::new(l.roster_x()+14,h-126,l.roster-28,1),LINE);}
        else if p.voice_page&&!form{fill(d,BoxR::new(l.main_x+20,h-134,l.main_w-40,1),LINE);}
    }
    if let Some(page)=p.social.page{
        match page{
            social_ui::Page::Contacts(_)=>{
                let r=l.client(SOCIAL_LOOKUP,true,call,false);rounded(d,BoxR::new(r.x-2,r.y-2,r.w+4,r.h+4),INPUT_BG,7);
                if let Some(row)=p.social.selected(){
                    rounded(d,BoxR::new(l.main_x+12,h-146,l.main_w-24,66),HEADER,9);
                    avatar_image(d,BoxR::new(l.main_x+20,h-137,44,44).raw(),p.bold,&row.display,row.avatar.then(||p.social.avatar(row.id,row.version)).flatten().map(|f|f.as_ref()));
                }else{
                    label(d,p.small,"Нет контактов в этом разделе",BoxR::new(l.main_x+18,(h/2-10).max(170),l.main_w-36,32).raw(),MUTED,1);
                }
            },
            social_ui::Page::Profile(id)=>{
                if let Some(profile)=p.social.profile_current(id){
                    avatar_image(d,BoxR::new(l.main_x+18,70,88,88).raw(),p.title_font,&profile.display_name,p.social.displayed_avatar(id).map(|f|f.as_ref()));
                    if p.user.as_ref().is_some_and(|u|u.id==id){for id in [PROFILE_DISPLAY,PROFILE_ABOUT]{
                        let r=l.client(id,true,call,false);rounded(d,BoxR::new(r.x-2,r.y-2,r.w+4,r.h+4),INPUT_BG,7);
                    }}
                }
            },
            social_ui::Page::Dm(_)=>rounded(d,BoxR::new(l.main_x+13,h-109,l.main_w-26,68),INPUT_BG,11),
        }
    }else if p.search_open{
        let r=l.client(ROOM_QUERY,true,call,false);
        rounded(d,BoxR::new(r.x-2,r.y-2,r.w+4,r.h+4),INPUT_BG,8);
    }else if form{
        if p.audio_settings{
            for id in [AUDIO_INPUT_LIST,AUDIO_OUTPUT_LIST]{
                let v=l.client(id,true,call,p.voice_page);
                rounded(d,BoxR::new(v.x-2,v.y-2,v.w+4,v.h+4),INPUT_BG,8);
            }
        }else{
            let v=l.client(VALUE,true,call,p.voice_page);
            rounded(d,BoxR::new(v.x-3,v.y-3,v.w+6,v.h+6),INPUT_BG,8);
        }
    }else if p.media.page{
        paint_media(p,d);
    }else if p.chat.is_some()&&!p.voice_page{
        rounded(d,BoxR::new(l.main_x+13,h-79,l.main_w-26,57),INPUT_BG,11);
    }else if p.voice_page{
        // Active account call only: participant cards represent actual roster.
        if let Some(snapshot)=p.voice.as_ref().and_then(|v|v.last.as_ref()){
            let members=&snapshot.participants;
            if l.roster>0 && !members.is_empty(){
                let cards=(members.len().min(3)) as i32;
                let width=(l.main_w-36-(cards-1)*10)/cards;
                for (i,person) in members.iter().take(3).enumerate(){
                    let r=BoxR::new(l.main_x+18+i as i32*(width+10),(h/2-83).max(110),width,150);
                    rounded(d,r,0x323444,12);
                    let a=(width-55)/2;
                    avatar(d,BoxR::new(r.x+a,r.y+22,55,55).raw(),p.bold,&person.member.username);
                    label(d,p.bold,&person.member.username,BoxR::new(r.x+4,r.y+87,r.w-8,24).raw(),TEXT,1);
                    label(d,p.small,if person.member.mic{"Микрофон вкл."}else{"Микрофон выкл."},BoxR::new(r.x+4,r.y+113,r.w-8,22).raw(),MUTED,1);
                }
            }
        }
    }else{
        rounded(d,BoxR::new(l.main_x+l.main_w/2-26,h/2-75,52,52),0x39375a,26);
        waveform(d,l.main_x+l.main_w/2,h/2-49,LAVENDER);
    }
}

#[cfg(test)]
mod test {
    use super::split_message;
    #[test]
    fn message_continuations_preserve_unicode_whitespace_and_blank_lines() {
        let input = "Привет 🎮

друзья
".repeat(70) + &"宽".repeat(400);
        for width in [120, 350, 840] {
            let rows = split_message(&input,width);
            assert!(rows.len()>1);
            assert_eq!(rows.concat(),input);
            assert!(rows.iter().all(|r| !r.is_empty()));
        }
        assert_eq!(split_message("",100),vec![String::new()]);
    }
}

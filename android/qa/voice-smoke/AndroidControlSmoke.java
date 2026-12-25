package app.takt.mobile;

import java.util.*;
import java.util.concurrent.*;
import java.util.function.BooleanSupplier;
import java.nio.ByteBuffer;
import okhttp3.*;
import okio.ByteString;
import org.json.*;

/** Real Android production controller ↔ real Node TLS broker ↔ simulated consenting Windows host.
 *  The host only records validated wire events. No operating-system input or real screen capture. */
public final class AndroidControlSmoke {
 static void check(boolean ok,String why){if(!ok)throw new AssertionError(why);}
 static void waitFor(String why,BooleanSupplier condition)throws Exception{
   long until=System.nanoTime()+TimeUnit.SECONDS.toNanos(8);
   while(System.nanoTime()<until){if(condition.getAsBoolean())return;Thread.sleep(15);}
   check(condition.getAsBoolean(),why);
 }
 static JSONObject action(Api a,Object... args)throws Exception{return a.call("action",Api.object(args));}
 static class Host extends WebSocketListener {
   volatile WebSocket ws;volatile String failure="";
   final List<JSONObject> events=new CopyOnWriteArrayList<>();
   @Override public void onMessage(WebSocket w,String text){
     try{
       JSONObject msg=new JSONObject(text);events.add(msg);
       if("ping".equals(msg.getString("type")))w.send(Api.object("type","pong","n",msg.getLong("n")).toString());
     }catch(Exception invalid){failure="bad event";}
   }
   @Override public void onFailure(WebSocket w,Throwable e,Response r){failure="connection";}
   @Override public void onClosing(WebSocket w,int code,String reason){failure="closed "+code;}
   void send(Object... pairs){check(ws.send(Api.object(pairs).toString()),"host send");}
   JSONObject latest(String type){
     for(int i=events.size()-1;i>=0;i--)if(events.get(i).optString("type").equals(type))return events.get(i);
     return null;
   }
   JSONObject await(String type)throws Exception{waitFor(type,()->latest(type)!=null||!failure.isEmpty());check(failure.isEmpty(),failure);return latest(type);}
   long count(String type){return events.stream().filter(j->j.optString("type").equals(type)).count();}
   void frame(long id,long seq,byte[] jpeg){
     check(ws.send(ByteString.of(ByteBuffer.allocate(9+jpeg.length).put((byte)1).putInt((int)id).putInt((int)seq).put(jpeg).array())),"host frame");
   }
 }
 static byte[] fixture()throws Exception{
   java.awt.image.BufferedImage i=new java.awt.image.BufferedImage(64,48,java.awt.image.BufferedImage.TYPE_INT_RGB);
   java.awt.Graphics2D g=i.createGraphics();g.setColor(java.awt.Color.BLUE);g.fillRect(0,0,32,48);
   g.setColor(java.awt.Color.ORANGE);g.fillRect(32,0,32,48);g.dispose();
   java.io.ByteArrayOutputStream out=new java.io.ByteArrayOutputStream();javax.imageio.ImageIO.write(i,"jpeg",out);
   return VisualImage.withoutMetadata(out.toByteArray());
 }
 public static void main(String[] args)throws Exception{
   System.setProperty("javax.net.ssl.trustStorePassword",Objects.requireNonNull(System.getenv("TAKT_SMOKE_STORE_PASS")));
   String base=args[0];check(base.matches("https://127\\.0\\.0\\.1:[0-9]+"),"loopback only");
   if(args.length==2&&"fallback".equals(args[1])){
     Api a=new Api(base);long self=a.call("register",Api.object("username","fallback_android","password",UUID.randomUUID().toString())).getJSONObject("user").getLong("id");
     long cid=action(a,"action","community.create","name","Fallback QA").getLong("communityId");
     JSONArray channels=a.call("communities/"+cid,null).getJSONArray("channels");long ch=0;
     for(int i=0;i<channels.length();i++)if("voice".equals(channels.getJSONObject(i).getString("kind")))ch=channels.getJSONObject(i).getLong("id");
     Api.MediaTicket ticket=a.visualTicket("communities/"+cid+"/channels/"+ch+"/media-ticket");
     check(ticket.version==2||ticket.version==1,"older server fallback");
     var f=MediaSession.class.getDeclaredField("HTTP");f.setAccessible(true);OkHttpClient http=(OkHttpClient)f.get(null);
     MediaSession s=new MediaSession(cid,ch,self,new MediaSession.Events(){public void changed(){}public void ended(String why){}},http,ticket.version);
     try{s.connect(base,ticket.value);waitFor("fallback WSS ready",s::ready);check(!s.desktopRequestAvailable(),"older server remote input exposed");
       System.out.println("PASS actual prior-server v3 ticket fallback to v"+ticket.version+"; normal media WSS ready, desktop unavailable");
     }finally{s.close("left");http.dispatcher().executorService().shutdown();http.connectionPool().evictAll();}
     return;
   }
   Api owner=new Api(base),controller=new Api(base),legacy=new Api(base);
   long ownerId=owner.call("register",Api.object("username","fake_windows","password",UUID.randomUUID().toString())).getJSONObject("user").getLong("id");
   long controllerId=controller.call("register",Api.object("username","fake_android","password",UUID.randomUUID().toString())).getJSONObject("user").getLong("id");
   long legacyId=legacy.call("register",Api.object("username","legacy_view","password",UUID.randomUUID().toString())).getJSONObject("user").getLong("id");
   long cid=action(owner,"action","community.create","name","Desktop QA").getLong("communityId");
   for(Api peer:Arrays.asList(controller,legacy))action(peer,"action","invite.accept","code",action(owner,"action","invite.create","communityId",cid).getString("code"));
   JSONArray channels=owner.call("communities/"+cid,null).getJSONArray("channels");long ch=0;
   for(int i=0;i<channels.length();i++)if("voice".equals(channels.getJSONObject(i).getString("kind")))ch=channels.getJSONObject(i).getLong("id");
   check(ch>0,"voice channel");String prefix="communities/"+cid+"/channels/"+ch+"/";
   var h=MediaSession.class.getDeclaredField("HTTP");h.setAccessible(true);OkHttpClient http=(OkHttpClient)h.get(null);
   Host host=new Host();List<String> failures=new CopyOnWriteArrayList<>();
   MediaSession.Events events=new MediaSession.Events(){public void changed(){}public void ended(String why){if(!"left".equals(why))failures.add(why);}};
   MediaSession viewer=null,old=null;
   try{
     Api.MediaTicket hostTicket=owner.visualTicket(prefix+"media-ticket");
     check(hostTicket.version==3,"host v3");host.ws=http.newWebSocket(MediaSession.request(base,cid,ch,hostTicket.value,3),host);
     check(host.await("ready").getInt("version")==3,"host ready v3");
     host.send("type","start","kind","screen","width",64,"height",48,"fps",3,"profile","legacy","controlCapable",true,"desktopCapable",true);
     JSONObject started=host.await("started");long stream=started.getLong("streamId");check(started.getBoolean("desktopCapable"),"host capability");
     Api.MediaTicket ticket=controller.visualTicket(prefix+"media-ticket");check(ticket.version==3,"Android v3");
     viewer=new MediaSession(cid,ch,controllerId,events,http,3);viewer.connect(base,ticket.value);
     final MediaSession v=viewer;waitFor("controller ready",()->v.ready()||!failures.isEmpty());check(failures.isEmpty(),"controller error");
     waitFor("desktop owner roster",()->v.streams().stream().anyMatch(s->s.id==stream&&s.desktopCapable));
     Api.MediaTicket legacyTicket=legacy.mediaTicket(prefix+"media-ticket");check(legacyTicket.version==2,"legacy v2 ticket");
     old=new MediaSession(cid,ch,legacyId,events,http,2);old.connect(base,legacyTicket.value);final MediaSession l=old;
     waitFor("legacy ready",()->l.ready());waitFor("legacy sees only compatible metadata",()->l.streams().stream().anyMatch(s->s.id==stream&&!s.desktopCapable));
     v.watch(stream);waitFor("watch ack",()->v.watched()==stream);
     l.watch(stream);waitFor("legacy watch ack",()->l.watched()==stream);
     byte[] jpeg=fixture();host.frame(stream,0,jpeg);waitFor("valid viewed JPEG",()->v.takeFrame()!=null);
     waitFor("actual legacy JPEG",()->l.takeFrame()!=null);
     check(!v.desktopClick(10,10,"left")&&!v.desktopText("x"),"input before request");
     v.requestDesktop();JSONObject request=host.await("desktop.request");check(request.getLong("requesterId")==controllerId,"named request");
     long rid=request.getLong("requestId");host.send("type","desktop.answer","streamId",stream,"requestId",rid,"allow",true);
     JSONObject grant=host.await("desktop.granted");long grantId=grant.getLong("grantId");check(grant.getLong("controllerId")==controllerId,"grant identity");
     waitFor("viewer grant waiting arm",()->v.desktopAwaitingArm());check(!v.desktopMove(200,300)&&!v.desktopClick(200,300,"left"),"input before arm");
     check(host.count("desktop.input")==0,"unexpected OS event before arm");
     host.send("type","desktop.arm","streamId",stream,"grantId",grantId);host.await("desktop.armed");
     waitFor("controller armed",()->v.desktopArmed());
     Thread.sleep(2100);check(!v.desktopClick(1,2,"left"),"stale frame allowed");
     host.frame(stream,1,jpeg);waitFor("fresh armed viewer",()->v.desktopAllowed());
     check(v.desktopMove(12345,23456),"move");Thread.sleep(135);
     check(v.desktopClick(12345,23456,"left"),"left click");Thread.sleep(135);
     check(v.desktopClick(12345,23456,"right"),"right click");Thread.sleep(135);
     check(v.desktopScroll(12345,23456,-2),"scroll");Thread.sleep(135);
     check(!v.desktopText("ab")&&!v.desktopKey("Ctrl+Esc")&&!v.desktopClick(-1,2,"left"),"invalid events sent");
     check(v.desktopText("Ж"),"Unicode scalar");Thread.sleep(135);check(v.desktopKey("Enter"),"ordinary key");
     waitFor("six actual typed events",()->host.count("desktop.input")==6);
     List<JSONObject> received=new ArrayList<>();for(JSONObject j:host.events)if("desktop.input".equals(j.optString("type")))received.add(j);
     String[] types={"move","click","click","scroll","text","key"};
     for(int i=0;i<types.length;i++){
       JSONObject event=received.get(i);check(event.getLong("controllerId")==controllerId&&event.getLong("streamId")==stream&&event.getLong("grantId")==grantId&&event.getLong("seq")==i,"scope/sequence");
       check(types[i].equals(event.getJSONObject("event").getString("type")),"typed event");
     }
     check("Ж".equals(received.get(4).getJSONObject("event").getString("text")),"scalar intact");
     check(!l.desktopRequestAvailable()&&!l.desktopClick(5,5,"left"),"legacy desktop capability");
     // Host revocation immediately removes permission on the still-watched display.
     host.send("type","desktop.revoke","streamId",stream,"grantId",grantId);
     waitFor("host revoke",()->!v.desktopBusy());check(!v.desktopClick(500,600,"left")&&!v.desktopText("x"),"input after revoke");
     waitFor("roster free",()->v.desktopRequestAvailable());final long requests=host.count("desktop.request");
     v.requestDesktop();waitFor("second pending",()->host.count("desktop.request")>requests);
     JSONObject next=host.latest("desktop.request");long nextId=next.getLong("requestId");
     host.send("type","desktop.answer","streamId",stream,"requestId",nextId,"allow",false);
     waitFor("explicit owner denial",()->!v.desktopBusy());check(!v.desktopClick(10,20,"left"),"input after denial");
     waitFor("roster free after denial",v::desktopRequestAvailable);long req3=host.count("desktop.request"),grants=host.count("desktop.granted");
     v.requestDesktop();waitFor("third pending",()->host.count("desktop.request")>req3);
     long third=host.latest("desktop.request").getLong("requestId");host.send("type","desktop.answer","streamId",stream,"requestId",third,"allow",true);
     waitFor("second grant",()->host.count("desktop.granted")>grants);long secondGrant=host.latest("desktop.granted").getLong("grantId");
     waitFor("second waiting arm",v::desktopAwaitingArm);host.send("type","desktop.arm","streamId",stream,"grantId",secondGrant);
     waitFor("second arm",v::desktopArmed);long revocations=host.count("desktop.revoked");
     v.stopDesktop();waitFor("controller Stop revocation",()->host.count("desktop.revoked")>revocations&&!v.desktopBusy());
     check(host.latest("desktop.revoked").getLong("grantId")==secondGrant&&"controller".equals(host.latest("desktop.revoked").getString("reason")),"controller revoke identity");
     waitFor("roster free after Stop",v::desktopRequestAvailable);long req4=host.count("desktop.request");
     v.requestDesktop();waitFor("fourth pending",()->host.count("desktop.request")>req4);
     long fourth=host.latest("desktop.request").getLong("requestId");
     v.stopDesktop();waitFor("pending request canceled by unwatch",()->v.watched()==0&&!v.desktopBusy());
     host.send("type","desktop.answer","streamId",stream,"requestId",fourth,"allow",true);
     Thread.sleep(400);check(!v.desktopArmed()&&!v.desktopMove(1,2)&&host.count("desktop.input")==6,"stale request armed");
     check(failures.isEmpty(),"unexpected Android closes "+failures);
     System.out.println("PASS actual native TLS v3: explicit named approval and separate arm, stale-frame refusal; move, left/right click, scroll, one Unicode scalar, ordinary key delivered to fake host with exact ids/seq; legacy v2 viewing preserved; owner denial, host/controller revoke, canceled pending, late grant rejection; no hardware/injection.");
   }finally{
     if(viewer!=null)viewer.close("left");if(old!=null)old.close("left");if(host.ws!=null)host.ws.cancel();
     http.dispatcher().executorService().shutdown();http.connectionPool().evictAll();
   }
 }
}

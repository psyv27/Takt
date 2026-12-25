package app.takt.mobile;

import android.app.*;
import android.content.*;
import android.content.pm.ServiceInfo;
import android.media.projection.MediaProjection;
import android.media.projection.MediaProjectionManager;
import android.os.*;

/** Non-exported, non-sticky mediaProjection foreground service. On lock or Stop closes all sharing. */
public final class ProjectionService extends Service {
    static final String NOTICE_CHANNEL="takt_screen_sharing",STOP="app.takt.mobile.STOP_PROJECTION";
    private static final int NOTICE_ID=310;
    private static final Object LOCK=new Object();private static Offer pending;private static ProjectionService running;
    private static final class Offer {
        final MediaSession wire;Intent result;final int w,h,dpi,fps;final VisualProfile profile;
        Offer(MediaSession wire,Intent result,int w,int h,int dpi,int fps,VisualProfile profile){
            this.wire=wire;this.result=result;this.w=w;this.h=h;this.dpi=dpi;this.fps=fps;this.profile=profile;
        }
    }
    private Offer offer;private MediaProjection projection;private ProjectionVisual capture;
    private volatile boolean closed;
    private boolean receiver;
    private final Handler main=new Handler(Looper.getMainLooper());
    private final MediaProjection.Callback osStop=new MediaProjection.Callback(){
        @Override public void onStop(){finish("screen_stopped");}
    };
    private final BroadcastReceiver lock=new BroadcastReceiver(){
        @Override public void onReceive(Context c,Intent intent){if(Intent.ACTION_SCREEN_OFF.equals(intent.getAction()))finish("screen_locked");}
    };
    static boolean notifications(Context context){
        NotificationManager nm=context.getSystemService(NotificationManager.class);
        nm.createNotificationChannel(new NotificationChannel(NOTICE_CHANNEL,"Демонстрация экрана",NotificationManager.IMPORTANCE_LOW));
        return nm.areNotificationsEnabled()&&nm.getNotificationChannel(NOTICE_CHANNEL).getImportance()!=NotificationManager.IMPORTANCE_NONE;
    }
    static boolean sharing(MediaSession wire){
        synchronized(LOCK){return wire!=null&&(pending!=null&&pending.wire==wire||running!=null&&running.offer!=null&&running.offer.wire==wire&&!running.closed);}
    }
    static boolean launch(Context c,MediaSession wire,Intent result,int w,int h,int dpi,int fps,VisualProfile profile){
        if(wire==null||result==null||!wire.ready()||!notifications(c))return false;
        synchronized(LOCK){
            if(pending!=null||running!=null)return false;
            pending=new Offer(wire,result,w,h,dpi,fps,profile);
        }
        try{c.startForegroundService(new Intent(c,ProjectionService.class));return true;}
        catch(RuntimeException denied){synchronized(LOCK){if(pending!=null&&pending.wire==wire)pending=null;}return false;}
    }
    static void stop(Context c,MediaSession wire){
        ProjectionService target=null;boolean cancelled=false;
        synchronized(LOCK){
            if(pending!=null&&pending.wire==wire){pending=null;cancelled=true;}
            if(running!=null&&running.offer!=null&&running.offer.wire==wire)target=running;
        }
        if(target!=null)target.finish("screen_stopped");
        else if(cancelled)c.stopService(new Intent(c,ProjectionService.class));
    }
    @Override public IBinder onBind(Intent i){return null;}
    @Override public int onStartCommand(Intent intent,int flags,int id){
        if(intent!=null&&STOP.equals(intent.getAction())){finish("screen_stopped");return START_NOT_STICKY;}
        synchronized(LOCK){
            if(running!=null&&running!=this){stopSelf();return START_NOT_STICKY;}
            if(offer!=null)return START_NOT_STICKY;
            offer=pending;pending=null;running=this;
        }
        if(offer==null||!offer.wire.ready()){finish("closed");return START_NOT_STICKY;}
        try{
            Intent stop=new Intent(this,ProjectionService.class).setAction(STOP);
            PendingIntent stopAction=PendingIntent.getService(this,1,stop,PendingIntent.FLAG_UPDATE_CURRENT|PendingIntent.FLAG_IMMUTABLE);
            Intent open=new Intent(this,MainActivity.class).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP|Intent.FLAG_ACTIVITY_CLEAR_TOP);
            PendingIntent openApp=PendingIntent.getActivity(this,2,open,PendingIntent.FLAG_UPDATE_CURRENT|PendingIntent.FLAG_IMMUTABLE);
            Notification notification=new Notification.Builder(this,NOTICE_CHANNEL)
                .setSmallIcon(android.R.drawable.ic_menu_view).setContentTitle("Takt демонстрирует экран")
                .setContentText("Другие участники могут видеть выбранный экран.").setOngoing(true)
                .setVisibility(Notification.VISIBILITY_PRIVATE).setContentIntent(openApp)
                .addAction(new Notification.Action.Builder(null,"Остановить",stopAction).build()).build();
            startForeground(NOTICE_ID,notification,ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION);
            if(!getSystemService(PowerManager.class).isInteractive()||getSystemService(KeyguardManager.class).isKeyguardLocked())throw new IllegalStateException();
            IntentFilter filter=new IntentFilter(Intent.ACTION_SCREEN_OFF);
            if(Build.VERSION.SDK_INT>=33)registerReceiver(lock,filter,Context.RECEIVER_NOT_EXPORTED);else registerReceiver(lock,filter);
            receiver=true;
            Intent consent=offer.result;offer.result=null;
            projection=getSystemService(MediaProjectionManager.class).getMediaProjection(Activity.RESULT_OK,consent);
            if(projection==null)throw new IllegalStateException();
            projection.registerCallback(osStop,main);
            offer.wire.start("screen",offer.w,offer.h,offer.fps,offer.profile,new MediaSession.Start(){
                @Override public void ready(MediaSession.Stream stream){main.post(()->{
                    if(closed||offer==null||offer.wire.own()==null){finish("closed");return;}
                    capture=new ProjectionVisual(ProjectionService.this,projection,offer.w,offer.h,offer.dpi,offer.fps,offer.profile,new VisualCapture.Sink(){
                        @Override public boolean frame(byte[] jpeg){
                            if(closed)return false;
                            MediaSession.Stream own=offer.wire.own();
                            if(own==null||own.id!=stream.id){main.post(()->finish("screen_stopped"));return false;}
                            return offer.wire.frame(stream.id,jpeg);
                        }
                        @Override public void dropped(){if(!closed)offer.wire.droppedFrame(stream.id);}
                        @Override public void ended(String reason){main.post(()->finish("screen_stopped"));}
                    });
                    capture.start();
                });}
                @Override public void failed(String reason){main.post(()->finish("screen_failed"));}
            });
        }catch(RuntimeException failure){finish("screen_failed");}
        return START_NOT_STICKY;
    }
    private void finish(String reason){
        if(closed)return;closed=true;
        if(projection!=null)try{projection.unregisterCallback(osStop);}catch(RuntimeException ignored){}
        if(capture!=null){capture.close();capture=null;}
        else if(projection!=null)try{projection.stop();}catch(RuntimeException ignored){}
        projection=null;
        if(offer!=null)offer.wire.close(reason);
        if(receiver){try{unregisterReceiver(lock);}catch(RuntimeException ignored){}receiver=false;}
        synchronized(LOCK){if(running==this)running=null;}
        stopForeground(STOP_FOREGROUND_REMOVE);stopSelf();
    }
    @Override public void onTaskRemoved(Intent i){finish("screen_stopped");super.onTaskRemoved(i);}
    @Override public void onDestroy(){finish("screen_stopped");super.onDestroy();}
}

package app.takt.mobile;

import android.Manifest;
import android.annotation.SuppressLint;
import android.content.Context;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.ImageFormat;
import android.graphics.Matrix;
import android.hardware.camera2.*;
import android.hardware.camera2.params.StreamConfigurationMap;
import android.media.Image;
import android.media.ImageReader;
import android.os.Handler;
import android.os.HandlerThread;
import android.util.Size;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import java.util.Collections;

/** Explicit foreground camera. Periodic small JPEG captures; no audio, files or background service. */
final class CameraVisual implements VisualCapture {
    static final class Choice {
        final String id,label;
        Choice(String id,String label){this.id=id;this.label=label;}
    }
    static List<Choice> choices(Context c){
        List<Choice> result=new ArrayList<>();CameraManager manager=c.getSystemService(CameraManager.class);
        try{
            for(String id:manager.getCameraIdList()){
                Integer facing=manager.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING);
                String label=facing!=null&&facing==CameraCharacteristics.LENS_FACING_FRONT?"Фронтальная камера":
                    facing!=null&&facing==CameraCharacteristics.LENS_FACING_BACK?"Задняя камера":"Камера";
                result.add(new Choice(id,label+" · "+id));
            }
        }catch(Exception unavailable){}
        return result;
    }
    private final Context context;private final String cameraId;private final int width,height,fps,rotation;
    private final Sink sink;
    private HandlerThread thread;private Handler worker;private ImageReader reader;
    private CameraDevice device;private CameraCaptureSession session;
    private CaptureRequest request;
    private volatile boolean closed;
    private long lastFrame;
    CameraVisual(Context context,String cameraId,int w,int h,int fps,int displayRotation,Sink sink){
        this.context=context.getApplicationContext();this.cameraId=cameraId;width=w;height=h;this.fps=fps;rotation=displayRotation;this.sink=sink;
    }
    void start(){
        if(context.checkSelfPermission(Manifest.permission.CAMERA)!=PackageManager.PERMISSION_GRANTED){sink.ended("Нет разрешения на камеру.");return;}
        thread=new HandlerThread("takt-camera");thread.start();worker=new Handler(thread.getLooper());worker.post(this::open);
    }
    @SuppressLint("MissingPermission")
    private void open(){
        if(closed)return;
        try{
            CameraManager manager=context.getSystemService(CameraManager.class);
            CameraCharacteristics cc=manager.getCameraCharacteristics(cameraId);
            StreamConfigurationMap map=cc.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP);
            if(map==null)throw new IllegalStateException();
            Size[] sizes=map.getOutputSizes(ImageFormat.JPEG);
            Size chosen=null;long distance=Long.MAX_VALUE;
            if(sizes!=null)for(Size v:sizes){
                long area=(long)v.getWidth()*v.getHeight();
                if(area>1280L*960||v.getWidth()<32||v.getHeight()<32)continue;
                long d=Math.abs(area-(long)width*height);
                if(d<distance){chosen=v;distance=d;}
            }
            if(chosen==null)throw new IllegalStateException();
            reader=ImageReader.newInstance(chosen.getWidth(),chosen.getHeight(),ImageFormat.JPEG,2);
            Integer angle=cc.get(CameraCharacteristics.SENSOR_ORIENTATION),facing=cc.get(CameraCharacteristics.LENS_FACING);
            int sensor=angle==null?0:angle;boolean front=facing!=null&&facing==CameraCharacteristics.LENS_FACING_FRONT;
            int rotate=(sensor+(front?rotation:-rotation)+360)%360;
            reader.setOnImageAvailableListener(r->read(r,rotate),worker);
            manager.openCamera(cameraId,context.getMainExecutor(),new CameraDevice.StateCallback(){
                @Override public void onOpened(CameraDevice d){
                    if(closed){d.close();return;}
                    if(!worker.post(()->{
                    if(closed){d.close();return;}device=d;
                    try{
                        device.createCaptureSession(Collections.singletonList(reader.getSurface()),new CameraCaptureSession.StateCallback(){
                            @Override public void onConfigured(CameraCaptureSession s){
                                if(closed){s.close();return;}session=s;
                                try{
                                    CaptureRequest.Builder b=d.createCaptureRequest(CameraDevice.TEMPLATE_STILL_CAPTURE);
                                    b.addTarget(reader.getSurface());b.set(CaptureRequest.JPEG_ORIENTATION,0);
                                    b.set(CaptureRequest.JPEG_QUALITY,(byte)55);
                                    b.set(CaptureRequest.CONTROL_AE_MODE,CaptureRequest.CONTROL_AE_MODE_ON);
                                    b.set(CaptureRequest.FLASH_MODE,CaptureRequest.FLASH_MODE_OFF);
                                    request=b.build();captureNext();
                                }catch(Exception e){fail();}
                            }
                            @Override public void onConfigureFailed(CameraCaptureSession s){s.close();fail();}
                        },worker);
                    }catch(Exception e){fail();}
                    }))d.close();
                }
                @Override public void onDisconnected(CameraDevice d){d.close();fail();}
                @Override public void onError(CameraDevice d,int error){d.close();fail();}
            });
        }catch(Exception e){fail();}
    }
    private final Runnable expose=this::captureNext;
    private void captureNext(){
        if(closed||session==null||request==null)return;
        try{
            session.capture(request,new CameraCaptureSession.CaptureCallback(){
                @Override public void onCaptureCompleted(CameraCaptureSession s,CaptureRequest r,TotalCaptureResult v){if(!closed)worker.postDelayed(expose,Math.max(80,1000/fps));}
                @Override public void onCaptureFailed(CameraCaptureSession s,CaptureRequest r,CaptureFailure e){fail();}
            },worker);
        }catch(Exception e){fail();}
    }
    private void read(ImageReader source,int angle){
        try(Image image=source.acquireLatestImage()){
            if(image==null||closed)return;
            long n=android.os.SystemClock.elapsedRealtime();if(n-lastFrame<1000/fps)return;
            ByteBuffer buf=image.getPlanes()[0].getBuffer();
            if(buf.remaining()>1024*1024||buf.remaining()<32)return;
            byte[] in=new byte[buf.remaining()];buf.get(in);
            BitmapFactory.Options opts=new BitmapFactory.Options();opts.inJustDecodeBounds=true;
            BitmapFactory.decodeByteArray(in,0,in.length,opts);
            if(opts.outWidth<=0||opts.outHeight<=0||(long)opts.outWidth*opts.outHeight>1280L*960)return;
            opts.inJustDecodeBounds=false;
            Bitmap imageBitmap=BitmapFactory.decodeByteArray(in,0,in.length,opts);
            if(imageBitmap==null)return;
            Bitmap rotated=imageBitmap;
            try{
                if(angle!=0){Matrix m=new Matrix();m.postRotate(angle);rotated=Bitmap.createBitmap(imageBitmap,0,0,imageBitmap.getWidth(),imageBitmap.getHeight(),m,true);}
                byte[] jpeg=VisualEncode.jpeg(rotated,width,height,58);
                if(jpeg!=null&&!closed){lastFrame=n;sink.frame(jpeg);}
            }finally{if(rotated!=imageBitmap)rotated.recycle();imageBitmap.recycle();}
        }catch(RuntimeException e){fail();}
    }
    private void fail(){if(!closed){close();sink.ended("Камера недоступна.");}}
    @Override public void close(){
        if(closed)return;closed=true;
        Handler h=worker;if(h!=null)h.post(()->{
            h.removeCallbacksAndMessages(null);
            if(session!=null){try{session.close();}catch(RuntimeException ignored){}session=null;}
            if(device!=null){try{device.close();}catch(RuntimeException ignored){}device=null;}
            if(reader!=null){reader.close();reader=null;}
            thread.quitSafely();
        });
    }
}

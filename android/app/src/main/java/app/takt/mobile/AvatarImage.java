package app.takt.mobile;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.Arrays;
import java.util.Base64;

/** Bounded, metadata-free local avatar wire format. No original URI or path is transmitted. */
final class AvatarImage {
    static final int SIDE=128, MAX_JPEG=32*1024, MAX_SOURCE=8*1024*1024;
    static final int MAX_SOURCE_SIDE=8192, MAX_SOURCE_AREA=32*1024*1024;
    static byte[] read(InputStream in,int limit)throws IOException {
        if(in==null||limit<1)throw new IOException("avatar input");
        ByteArrayOutputStream out=new ByteArrayOutputStream();
        byte[] buffer=new byte[8192];
        for(int n;(n=in.read(buffer))!=-1;){
            if(n==0)throw new IOException("avatar input");
            if(n>limit-out.size())throw new IOException("avatar too large");
            out.write(buffer,0,n);
        }
        return out.toByteArray();
    }
    static int[] target(int width,int height){
        if(width<1||height<1||width>MAX_SOURCE_SIDE||height>MAX_SOURCE_SIDE||(long)width*height>MAX_SOURCE_AREA)
            throw new IllegalArgumentException("avatar dimensions");
        double scale=Math.min(1.0,768.0/Math.max(width,height));
        return new int[]{Math.max(1,(int)Math.round(width*scale)),Math.max(1,(int)Math.round(height*scale))};
    }
    static byte[] checked(byte[] bytes){
        if(bytes==null||bytes.length>MAX_JPEG)throw new IllegalArgumentException("avatar size");
        int[] size=VisualImage.jpegSize(bytes);
        if(size[0]!=SIDE||size[1]!=SIDE||!Arrays.equals(bytes,VisualImage.withoutMetadata(bytes)))
            throw new IllegalArgumentException("avatar format");
        return bytes;
    }
    static String base64(byte[] jpeg){return Base64.getEncoder().encodeToString(checked(jpeg));}
    private AvatarImage(){}
}
